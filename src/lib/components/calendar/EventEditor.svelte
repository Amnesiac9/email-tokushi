<script lang="ts">
  // The full event form, over the calendar (like replies over a message).
  import { onMount } from 'svelte';
  import Icon from '../ui/Icon.svelte';
  import RichTextEditor from '../compose/RichTextEditor.svelte';
  import EmailWebView from '../viewer/EmailWebView.svelte';
  import DateField from './fields/DateField.svelte';
  import TimeField from './fields/TimeField.svelte';
  import RecurrenceField from './fields/RecurrenceField.svelte';
  import AttendeesField from './fields/AttendeesField.svelte';
  import SchedulingAssistant from './SchedulingAssistant.svelte';
  import { eventEditor, draftRange, DEFAULT_MINUTES, DEFAULT_REMINDER } from '$lib/stores/eventEditor.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { emailDocument, sanitizeEmailHtml } from '$lib/emailHtml';
  import { addDays, dayKey, daysBetween } from '$lib/calendar/dates';
  import { zoneLabel, zoneList, zonedInstant, wallTime } from '$lib/calendar/zones';
  import type { ShowAs } from '$lib/api';

  const form = $derived(eventEditor.form!);
  const draft = $derived(form.draft);
  const event = $derived(form.event);
  const series = $derived(form.scope === 'series');

  const invited = $derived(form.invited);

  // A new event starts with its title (the `autofocus` attribute isn't
  // honoured for elements added later).
  let titleEl = $state<HTMLInputElement | null>(null);
  onMount(() => {
    if (!form.event) titleEl?.focus();
  });
  const heading = $derived(
    invited ? 'Meeting invitation'
      : !event ? 'New event'
      : series ? 'Edit series'
      : form.scope === 'following' ? 'Edit this and following'
      : event.series_id ? 'Edit occurrence'
      : 'Edit event',
  );
  const account = $derived(accountStore.accounts.find(a => a.id === draft.accountId));
  const RESPONSES = { accepted: 'Accepted', tentative: 'Tentative', declined: 'Declined', not_responded: 'Not answered yet', organizer: '', none: '' } as const;

  // ── Calendar ────────────────────────────────────────────────────────────
  /** New events: any writable calendar.  Edits: single events can move within the account. */
  const canMove = $derived(!event || (event.kind === 'single' && event.attendees.length === 0));

  // ── Meeting ─────────────────────────────────────────────────────────────
  /** Teams meetings: calendars that allow them, or an event that already is one. */
  const teams = $derived(
    !!calendarStore.calendars.find(c => c.account_id === draft.accountId && c.id === draft.calendarId)?.online_meetings
      || draft.online,
  );
  let assistant = $state(false);
  const range = $derived(draftRange(draft));

  function setAttendees(list: typeof draft.attendees) {
    draft.attendees = list;
    draft.attendeesChanged = true;
  }

  /** The scheduling assistant picked a start: same length, in the event's zone. */
  function pickStart(at: Date) {
    const w = wallTime(at, draft.timeZone);
    setStart(w.date, w.time);
  }
  const calendarGroups = $derived(
    accountStore.accounts
      .map(a => ({
        account: a,
        calendars: eventEditor.writable().filter(c => c.account_id === a.id && (!event || c.account_id === event.account_id)),
      }))
      .filter(g => g.calendars.length > 0),
  );
  const chosenCalendar = $derived(calendarStore.calendars.find(c => c.account_id === draft.accountId && c.id === draft.calendarId));
  function setCalendar(key: string) {
    const [accountId, ...rest] = key.split('/');
    draft.accountId = accountId;
    draft.calendarId = rest.join('/');
  }

  // ── Times ───────────────────────────────────────────────────────────────
  const localDay = (key: string) => {
    const [y, m, d] = key.split('-').map(Number);
    return new Date(y, m - 1, d);
  };
  const startDay = $derived(localDay(draft.startDate));
  const lengthOf = (r: { start: Date; end: Date }) => r.end.getTime() - r.start.getTime();

  /** Moving the start keeps the length (as in Outlook); half an hour where it has none. */
  function setStart(date: string, time: string) {
    let length = lengthOf(draftRange(draft));
    if (length <= 0) length = DEFAULT_MINUTES * 60_000;
    draft.startDate = date;
    draft.startTime = time;
    if (draft.allDay) {
      const days = Math.round(length / 86_400_000) - 1;
      draft.endDate = dayKey(addDays(startDay, Math.max(0, days)));
    } else {
      const end = wallTime(new Date(zonedInstant(date, time, draft.timeZone).getTime() + length), draft.timeZone);
      draft.endDate = end.date;
      draft.endTime = end.time;
    }
  }

  /** The end is within a day of the start: it's picked by how long the event is. */
  const endByLength = $derived(lengthOf(range) >= 0 && lengthOf(range) < 86_400_000);

  /** An end earlier in the day than the start is on the next day. */
  function setEndTime(time: string) {
    if (endByLength) draft.endDate = time > draft.startTime ? draft.startDate : dayKey(addDays(startDay, 1));
    draft.endTime = time;
    fixEnd();
  }

  /** An end day before the start's moves the whole event back. */
  function setEndDate(date: string) {
    const back = daysBetween(localDay(draft.endDate), localDay(date));
    if (date < draft.startDate) draft.startDate = draft.allDay ? date : dayKey(addDays(startDay, back));
    draft.endDate = date;
    fixEnd();
  }

  /** An end that isn't after the start is half an hour after it. */
  function fixEnd() {
    if (!draft.allDay && lengthOf(draftRange(draft)) <= 0) setStart(draft.startDate, draft.startTime);
  }

  /** Said when the event ends on another day than it starts, in case that's a slip. */
  const overDays = $derived.by(() => {
    const days = daysBetween(startDay, localDay(draft.endDate));
    if (days <= 0) return null;
    const last = localDay(draft.endDate).toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' });
    return days === 1 && !draft.allDay ? `Ends the next day, ${last}` : `Runs over ${days + 1} days, until ${last}`;
  });

  function setAllDay(on: boolean) {
    draft.allDay = on;
    if (on) {
      if (draft.endDate < draft.startDate) draft.endDate = draft.startDate;
      if (draft.showAs === 'busy') draft.showAs = 'free';
      draft.reminder = null;
    } else {
      if (draft.showAs === 'free') draft.showAs = 'busy';
      if (draft.reminder === null) draft.reminder = DEFAULT_REMINDER;
      if (draft.endDate !== draft.startDate) draft.endDate = draft.startDate;
      fixEnd();
    }
  }

  const endsBeforeStart = $derived.by(() => {
    const { start, end } = draftRange(draft);
    return end < start;
  });

  let pickZone = $state(false);
  const zones = $derived(zoneList());

  // ── Other fields ────────────────────────────────────────────────────────
  const REMINDERS: { value: number | null; label: string }[] = [
    { value: null, label: "Don't remind me" },
    { value: 0, label: 'At the start' },
    { value: 5, label: '5 minutes before' },
    { value: 15, label: '15 minutes before' },
    { value: 30, label: '30 minutes before' },
    { value: 60, label: '1 hour before' },
    { value: 120, label: '2 hours before' },
    { value: 720, label: '12 hours before' },
    { value: 1440, label: '1 day before' },
    { value: 10080, label: '1 week before' },
  ];
  const reminders = $derived(
    REMINDERS.some(r => r.value === draft.reminder)
      ? REMINDERS
      : [...REMINDERS, { value: draft.reminder, label: `${draft.reminder} minutes before` }],
  );

  const SHOW_AS: { value: ShowAs; label: string }[] = [
    { value: 'free', label: 'Free' },
    { value: 'working_elsewhere', label: 'Working elsewhere' },
    { value: 'tentative', label: 'Tentative' },
    { value: 'busy', label: 'Busy' },
    { value: 'away', label: 'Away' },
  ];

  const tagDefs = $derived(messageFlagsStore.getTagDefs(draft.accountId));
  const otherTags = $derived(tagDefs.filter(t => !draft.categories.includes(t.name)));

  // ── Description ─────────────────────────────────────────────────────────
  /** An existing description shows in a safe frame until you choose to edit it. */
  let editingBody = $state(false);
  const showPreview = $derived(!!event && !editingBody && !draft.bodyChanged && draft.bodyHtml.trim() !== '');
  const preview = $derived(
    showPreview
      ? emailDocument({ html: draft.bodyHtml }, {}, { dark: settingsStore.emailDark, remoteContent: false, palette: settingsStore.emailPalette })
      : null,
  );

  function onKeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && (e.key === 's' || e.key === 'Enter')) {
      e.preventDefault();
      eventEditor.submit();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="editor" onkeydown={onKeydown}>
  <header class="ed-head">
    <h2>{heading}</h2>
    <div class="spacer"></div>
    {#if invited && event}
      {#if RESPONSES[event.my_response]}<span class="ed-response">{RESPONSES[event.my_response]}</span>{/if}
      <button class="ed-btn" onclick={() => { eventEditor.close(); eventEditor.respond(event, 'accept'); }}>Accept</button>
      <button class="ed-btn" onclick={() => { eventEditor.close(); eventEditor.respond(event, 'tentative'); }}>Tentative</button>
      <button class="ed-btn danger" onclick={() => { eventEditor.close(); eventEditor.openAnswer(event, 'decline'); }}>Decline…</button>
    {:else if event && !form.loading}
      <button class="ed-btn danger" onclick={() => eventEditor.requestDelete(event)}>
        <Icon name="trash" size={13} /> Delete
      </button>
    {/if}
    <button class="ed-btn" onclick={() => eventEditor.close()}>Discard</button>
    <button class="ed-btn primary" disabled={form.saving || form.loading || endsBeforeStart} onclick={() => eventEditor.submit()}>
      {eventEditor.sends ? (form.saving ? 'Sending…' : 'Send') : form.saving ? 'Saving…' : 'Save'}
    </button>
  </header>

  <div class="ed-body">
    <div class="ed-inner">
      <input
        class="ed-title"
        placeholder="Add a title"
        aria-label="Title"
        bind:value={draft.title}
        bind:this={titleEl}
        readonly={invited}
      />
      {#if invited}
        <p class="ed-note">{event?.organizer?.name || event?.organizer?.address} organises this meeting. You can change your reminder, show as and categories.</p>
      {/if}

      <div class="ed-row">
        <span class="ed-icon"><Icon name="users" size={15} /></span>
        <AttendeesField
          attendees={draft.attendees}
          accountId={draft.accountId}
          responses={event?.attendees ?? []}
          disabled={invited}
          onchange={setAttendees}
        />
      </div>

      {#if form.error}<p class="ed-error" role="alert">{form.error}</p>{/if}

      <div class="ed-row">
        <span class="ed-icon"><Icon name="calendar" size={15} /></span>
        <select
          class="ed-select"
          aria-label="Calendar"
          value={`${draft.accountId}/${draft.calendarId}`}
          disabled={!canMove || invited}
          onchange={(e) => setCalendar((e.target as HTMLSelectElement).value)}
        >
          {#each calendarGroups as g (g.account.id)}
            <optgroup label={accountStore.name(g.account)}>
              {#each g.calendars as c (c.id)}
                <option value={`${c.account_id}/${c.id}`}>{c.name}</option>
              {/each}
            </optgroup>
          {/each}
        </select>
        {#if chosenCalendar}<span class="cal-swatch" style:--cal={calendarStore.colorOf(chosenCalendar)}></span>{/if}
      </div>

      <div class="ed-row">
        <span class="ed-icon"><Icon name="clock" size={15} /></span>
        <div class="ed-times">
          <div class="ed-line">
            <DateField label="Start date" value={draft.startDate} disabled={invited} onchange={(v) => setStart(v, draft.startTime)} />
            {#if !draft.allDay}
              <TimeField label="Start time" value={draft.startTime} disabled={invited} onchange={(v) => setStart(draft.startDate, v)} />
            {/if}
            <span class="to">to</span>
            {#if !draft.allDay}
              <TimeField label="End time" value={draft.endTime} disabled={invited} from={endByLength ? draft.startTime : undefined} onchange={setEndTime} />
            {/if}
            <DateField label="End date" value={draft.endDate} disabled={invited} onchange={setEndDate} />
            <label class="check">
              <input type="checkbox" checked={draft.allDay} disabled={invited} onchange={(e) => setAllDay((e.target as HTMLInputElement).checked)} />
              All day
            </label>
          </div>
          {#if endsBeforeStart}<p class="ed-warn error">The event ends before it starts.</p>
          {:else if overDays}<p class="ed-warn" role="status"><Icon name="alert" size={13} /> {overDays}</p>{/if}
          {#if !draft.allDay}
            {#if pickZone}
              <select
                class="ed-select zone"
                aria-label="Time zone"
                value={draft.timeZone}
                onchange={(e) => { draft.timeZone = (e.target as HTMLSelectElement).value; }}
              >
                {#each zones as z (z)}
                  <option value={z}>{zoneLabel(z)}</option>
                {/each}
              </select>
            {:else}
              <button class="link" disabled={invited} onclick={() => (pickZone = true)}>Time zone: {zoneLabel(draft.timeZone)}</button>
            {/if}
          {/if}
          {#if !invited && !draft.allDay}
            <button class="link" onclick={() => (assistant = !assistant)}>
              {assistant ? 'Hide the scheduling assistant' : 'Scheduling assistant'}
            </button>
          {/if}
        </div>
      </div>

      {#if assistant && !invited && !draft.allDay && account}
        <SchedulingAssistant
          accountId={draft.accountId}
          me={account.email}
          attendees={draft.attendees}
          start={range.start}
          end={range.end}
          onpick={pickStart}
        />
      {/if}

      {#if teams || draft.attendees.length > 0}
        <div class="ed-row">
          <span class="ed-icon"><Icon name="video" size={15} /></span>
          {#if teams}
            <label class="check first">
              <input
                type="checkbox"
                checked={draft.online}
                disabled={invited}
                onchange={(e) => { draft.online = (e.target as HTMLInputElement).checked; draft.onlineChanged = true; }}
              />
              Teams meeting
            </label>
          {:else}
            <span class="muted">This calendar can't host Teams meetings.</span>
          {/if}
        </div>
      {/if}

      {#if !invited && (!event || series || form.scope === 'following' || event.kind === 'single')}
        <div class="ed-row">
          <span class="ed-icon"><Icon name="repeat" size={15} /></span>
          {#if form.loading}
            <span class="muted">Loading…</span>
          {:else}
            <RecurrenceField
              recurrence={draft.recurrence}
              start={startDay}
              allowNone={!series}
              onchange={(r) => { draft.recurrence = r; draft.recurrenceChanged = true; }}
            />
          {/if}
        </div>
      {/if}

      <div class="ed-row">
        <span class="ed-icon"><Icon name="mapPin" size={15} /></span>
        <input class="ed-input" placeholder="Add a location" aria-label="Location" bind:value={draft.location} readonly={invited} />
      </div>

      <div class="ed-row">
        <span class="ed-icon"><Icon name="bell" size={15} /></span>
        <div class="ed-line">
          <select
            class="ed-select"
            aria-label="Reminder"
            value={draft.reminder === null ? 'none' : String(draft.reminder)}
            onchange={(e) => { const v = (e.target as HTMLSelectElement).value; draft.reminder = v === 'none' ? null : Number(v); }}
          >
            {#each reminders as r (r.value)}
              <option value={r.value === null ? 'none' : String(r.value)}>{r.label}</option>
            {/each}
          </select>
          <select class="ed-select" aria-label="Show as" bind:value={draft.showAs}>
            {#each SHOW_AS as s (s.value)}
              <option value={s.value}>{s.label}</option>
            {/each}
          </select>
          <label class="check">
            <input
              type="checkbox"
              checked={draft.sensitivity !== 'normal'}
              onchange={(e) => (draft.sensitivity = (e.target as HTMLInputElement).checked ? 'private' : 'normal')}
            />
            Private
          </label>
        </div>
      </div>

      <div class="ed-row">
        <span class="ed-icon"><Icon name="tag" size={15} /></span>
        <div class="ed-line chips">
          {#each draft.categories as name (name)}
            <span class="chip" style:--chip={messageFlagsStore.getTagColor(draft.accountId, name)}>
              {name}
              <button aria-label="Remove {name}" onclick={() => (draft.categories = draft.categories.filter(c => c !== name))}>×</button>
            </span>
          {/each}
          {#if otherTags.length}
            <select
              class="ed-select small"
              aria-label="Add a category"
              value=""
              onchange={(e) => {
                const v = (e.target as HTMLSelectElement).value;
                if (v) draft.categories = [...draft.categories, v];
                (e.target as HTMLSelectElement).value = '';
              }}
            >
              <option value="">Add a category…</option>
              {#each otherTags as t (t.name)}
                <option value={t.name}>{t.name}</option>
              {/each}
            </select>
          {:else if !draft.categories.length}
            <span class="muted">No categories yet (they're the same as mail tags).</span>
          {/if}
        </div>
      </div>

      <div class="ed-desc">
        {#if form.loading}
          <p class="muted">Loading the description…</p>
        {:else if showPreview && preview}
          <div class="desc-frame">
            <EmailWebView html={preview.html} darkMode={settingsStore.emailDark} darkBg={settingsStore.emailPalette.bg} accountId={draft.accountId} />
          </div>
          {#if !invited}<button class="link" onclick={() => (editingBody = true)}>Edit the description</button>{/if}
        {:else if invited}
          <p class="muted">No description.</p>
        {:else}
          <RichTextEditor
            placeholder="Add a description"
            initialHtml={draft.bodyHtml ? sanitizeEmailHtml(draft.bodyHtml) : ''}
            onUpdate={(html) => { draft.bodyHtml = html; draft.bodyChanged = true; }}
          />
        {/if}
      </div>
    </div>
  </div>
</div>

<style>
  .editor {
    position: absolute;
    inset: 0;
    z-index: 40;
    display: flex;
    flex-direction: column;
    background: var(--bg-base);
  }

  .ed-head {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 48px;
    padding: 0 16px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }

  .spacer {
    flex: 1;
  }

  .ed-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 14px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }

  .ed-btn:hover:not(:disabled) {
    background: var(--bg-overlay);
  }

  .ed-btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .ed-btn.primary:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  .ed-btn.danger {
    color: var(--color-error);
  }

  .ed-btn:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .ed-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  .ed-inner {
    max-width: 780px;
    margin: 0 auto;
    padding: 20px 24px 40px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .ed-title {
    border: none;
    border-bottom: 2px solid var(--border-muted);
    background: transparent;
    padding: 6px 2px;
    font: inherit;
    font-size: 20px;
    font-weight: 600;
    color: var(--text-primary);
    outline: none;
  }

  .ed-title:focus {
    border-bottom-color: var(--accent);
  }

  .ed-row {
    display: flex;
    align-items: flex-start;
    gap: 12px;
  }

  .ed-icon {
    width: 20px;
    padding-top: 7px;
    display: flex;
    justify-content: center;
    color: var(--text-tertiary);
    flex-shrink: 0;
  }

  .ed-times {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .ed-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .to {
    color: var(--text-tertiary);
    font-size: 13px;
  }

  .check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--text-primary);
    margin-left: 4px;
  }

  .ed-select,
  .ed-input {
    height: 30px;
    padding: 0 8px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 13px;
  }

  .ed-select:disabled {
    opacity: 0.6;
  }

  .ed-select.zone {
    max-width: 360px;
  }

  .ed-select.small {
    height: 26px;
    font-size: 12px;
  }

  .ed-input {
    flex: 1;
    min-width: 0;
  }

  .ed-response {
    font-size: 12px;
    color: var(--text-secondary);
    margin-right: 4px;
  }

  .ed-note {
    margin: -4px 0 0;
    font-size: 12.5px;
    color: var(--text-secondary);
  }

  .check.first {
    margin-left: 0;
    padding-top: 6px;
  }

  .link:disabled {
    color: var(--text-tertiary);
    cursor: default;
    text-decoration: none;
  }

  .cal-swatch {
    width: 12px;
    height: 12px;
    margin-top: 9px;
    border-radius: 3px;
    background: var(--cal);
  }

  .link {
    align-self: flex-start;
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }

  .link:hover {
    text-decoration: underline;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 4px 2px 9px;
    border-radius: 12px;
    font-size: 12px;
    background: color-mix(in srgb, var(--chip) 22%, transparent);
    border: 1px solid color-mix(in srgb, var(--chip) 45%, transparent);
  }

  .chip button {
    border: none;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
    font-size: 13px;
    line-height: 1;
    padding: 0 3px;
  }

  .muted {
    margin: 0;
    padding-top: 6px;
    font-size: 12.5px;
    color: var(--text-tertiary);
  }

  .ed-error {
    margin: 0;
    padding: 8px 10px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--color-error) 14%, transparent);
    color: var(--text-primary);
    font-size: 13px;
  }

  .ed-warn {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: 12px;
    color: var(--color-warning);
  }

  .ed-warn.error {
    color: var(--color-error);
  }

  .ed-desc {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-height: 220px;
    margin-top: 4px;
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    padding: 4px;
  }

  .desc-frame {
    height: 260px;
    display: flex;
    flex-direction: column;
  }
</style>
