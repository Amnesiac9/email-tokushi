<script lang="ts">
  // On a meeting email: what it's about, your answer (Accept / Tentative /
  // Decline), clashes with your calendar, and a way to see it there.  A
  // calendar file or meeting details in the text (a pasted Zoom invitation)
  // offer Add to calendar instead, and a time the text suggests ("How about
  // 1pm today?") a way to schedule it.
  import Icon from '../ui/Icon.svelte';
  import { api, type CalendarEvent, type MeetingInvite, type MessageSummary } from '$lib/api';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { describeSoon, describeWhen, eventEnd, eventStart } from '$lib/calendar/dates';
  import { eventTitle } from '$lib/calendar/eventStyle';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { meetingSuggestions } from '$lib/stores/meetingSuggestions.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';

  let { message }: { message: MessageSummary } = $props();

  let invite = $state<MeetingInvite | null>(null);
  let clashes = $state<CalendarEvent[]>([]);
  let ticket = 0;

  const account = $derived(accountStore.accounts.find(a => a.id === message.account_id));
  const provider = $derived(account?.provider);
  /** Once the body has loaded: invitations and calendar files are read with
   *  it, and meeting details from its text. */
  const ready = $derived(
    messageStore.selectedId === message.id && !messageStore.bodyLoading && messageStore.selectedBody !== null,
  );
  /** A time suggested in the text, or in the email it answers; not scheduled yet. */
  const suggested = $derived((invite?.source === 'suggested' || invite?.source === 'answered') && !invite.in_calendar);
  const hidden = $derived(
    suggested && (!settingsStore.general.suggestMeetings || meetingSuggestions.settled(message.id) || eventEditor.writable().length === 0),
  );
  /** A calendar file, or a meeting in the text: an event to add, rather than an invitation to answer. */
  const toAdd = $derived(invite?.source === 'file' || invite?.source === 'text' || invite?.source === 'suggested' || invite?.source === 'answered');
  /** In a calendar (this account's, or another's with the same address):
   *  answered there.  Otherwise it goes into this account's calendar, which
   *  Gmail doesn't have yet and an account with its calendar off can't take. */
  const canAnswer = $derived(!!invite?.in_calendar || (provider !== 'gmail' && !!account?.use_calendar));
  const whyNot = $derived(
    provider === 'gmail' ? 'Gmail calendars come with Sign in with Google (planned)' : "This account's calendar is turned off",
  );
  /** Not in your calendar yet: answers go through the email. */
  const fromEmail = $derived(invite !== null && !invite.in_calendar ? message.id : null);
  const answeredHere = $derived(eventEditor.answered.get(message.id));

  async function load(id: number) {
    const mine = ++ticket;
    try {
      const found = await api.getMeetingInvite(id);
      if (mine !== ticket) return;
      invite = found;
      clashes = [];
      const e = found?.event;
      if (found?.kind === 'request' && e) {
        const from = eventStart(e);
        const to = eventEnd(e);
        const around = await api.listCalendarEvents(from.toISOString(), to.toISOString());
        if (mine !== ticket) return;
        clashes = around.filter(x =>
          x.id !== e.id && !x.all_day && x.show_as !== 'free' && !x.is_cancelled && x.my_response !== 'declined'
          && new Date(x.start) < to && new Date(x.end) > from);
      }
    } catch (err) {
      if (mine === ticket) invite = null;
      console.error('Meeting details failed:', err);
    }
  }

  $effect(() => {
    invite = null;
    clashes = [];
    if (ready) load(message.id);
  });

  // The meeting reaches the calendar with a sync: look again then (an
  // event to add may go into any account's calendar).
  $effect(() => {
    const off = api.onEvent(ev => {
      if (ev.type === 'calendar_changed' && (ev.account_id === message.account_id || toAdd) && ready) load(message.id);
    });
    return () => { off.then(unlisten => unlisten()); };
  });

  // A suggested time that goes by while the email is open: the bar goes too.
  $effect(() => {
    if (!suggested || !invite?.event) return;
    const left = eventStart(invite.event).getTime() - Date.now();
    // Timers don't run longer than about 24 days.
    if (left > 2 ** 31 - 2000) return;
    const id = message.id;
    const timer = setTimeout(() => load(id), Math.max(0, left) + 1000);
    return () => clearTimeout(timer);
  });

  function show(e: CalendarEvent) {
    uiStore.setMode('calendar');
    calendarStore.opened();
    calendarStore.goTo(eventStart(e), calendarStore.view === 'month' ? 'week' : undefined);
  }

  async function answer(response: 'accept' | 'tentative') {
    if (!invite?.event) return;
    await eventEditor.respond(invite.event, response, fromEmail);
    load(message.id);
  }

  const LABELS = { accepted: 'You accepted', tentative: 'You said tentative', declined: 'You declined', not_responded: '', none: '', organizer: '' } as const;
  const ANSWERED = { accept: 'accepted', tentative: 'tentative', decline: 'declined' } as const;
  const conflicts = $derived(
    clashes.length === 0
      ? 'No conflicts in your calendar'
      : `Conflicts with ${clashes.slice(0, 2).map(c => eventTitle(c)).join(', ')}${clashes.length > 2 ? ` and ${clashes.length - 2} more` : ''}`,
  );
  /** Your answer: from the calendar, or given here to an emailed invitation. */
  const mine = $derived(invite?.event ? (invite.in_calendar || !answeredHere ? invite.event.my_response : ANSWERED[answeredHere]) : 'none');
</script>

{#if invite && !hidden}
  {@const e = invite.event}
  <div class="invite" class:cancelled={invite.kind === 'cancelled'}>
    <Icon name="calendar" size={15} />
    <div class="inv-text">
      {#if invite.kind === 'cancelled'}
        <strong>This meeting was cancelled.</strong>
        {#if e}<span class="inv-sub">{eventTitle(e)} · {describeWhen(e)}</span>{/if}
      {:else if e && suggested}
        <strong>Meet {describeSoon(eventStart(e), clock.today)}?</strong>
        <span class="inv-sub" class:warn={clashes.length > 0}>{invite.source === 'answered' ? 'Suggested in the email this answers' : 'Suggested in this email'} · {conflicts}</span>
      {:else if e}
        <strong>{eventTitle(e)}</strong>
        <span class="inv-sub">
          {describeWhen(e)}{invite.series ? ' · Repeats' : ''}{invite.service ? ` · ${invite.service}` : e.location ? ` · ${e.location}` : ''}
        </span>
        {#if invite.kind === 'request' && !invite.in_calendar}
          <span class="inv-sub">
            {#if invite.source === 'text'}Meeting details automatically detected in this email.
            {:else if toAdd || canAnswer}Not in your calendar yet
            {:else}{whyNot}
            {/if}
          </span>
        {/if}
        {#if invite.kind === 'request'}
          <span class="inv-sub" class:warn={clashes.length > 0}>
            {conflicts}
          </span>
        {/if}
      {:else}
        <strong>Meeting invitation</strong>
        <span class="inv-sub">It shows here once it's in your calendar.</span>
      {/if}
    </div>
    <div class="inv-actions">
      {#if toAdd && e && !invite.in_calendar}
        <button class="inv-btn primary" onclick={() => eventEditor.addFromMessage(message, suggested)}>
          <Icon name="calendar" size={12} /> {suggested ? 'Schedule…' : 'Add to calendar'}
        </button>
        {#if suggested}
          <button class="inv-btn icon" aria-label="Dismiss" title="Dismiss" onclick={() => meetingSuggestions.settle(message.id)}>
            <Icon name="close" size={12} />
          </button>
        {/if}
      {:else if invite.kind === 'request' && e && !e.is_organizer && canAnswer && !toAdd}
        {#if LABELS[mine]}<span class="inv-state">{LABELS[mine]}</span>{/if}
        <button class="inv-btn" class:on={mine === 'accepted'} onclick={() => answer('accept')}>Accept</button>
        <button class="inv-btn" class:on={mine === 'tentative'} onclick={() => answer('tentative')}>Tentative</button>
        <button class="inv-btn" onclick={() => eventEditor.openAnswer(e, 'decline', false, fromEmail)}>Decline</button>
        <button
          class="inv-btn icon"
          aria-label="More answers"
          onclick={(ev) => contextMenu.open(ev, [
            { label: 'Answer with a note…', icon: 'reply', action: () => eventEditor.openAnswer(e, 'accept', false, fromEmail) },
            { label: 'Propose a new time…', icon: 'clock', action: () => eventEditor.openAnswer(e, 'tentative', true, fromEmail) },
          ])}
        ><Icon name="more" size={13} /></button>
      {:else if invite.kind === 'cancelled' && e && invite.in_calendar}
        <button class="inv-btn" onclick={async () => { await eventEditor.remove(e, invite?.series ? 'series' : 'occurrence'); load(message.id); }}>
          Remove from calendar
        </button>
      {/if}
      {#if e && invite.in_calendar}<button class="inv-btn" onclick={() => show(e)}>Show in calendar</button>{/if}
    </div>
  </div>
  {#if eventEditor.error && uiStore.mode === 'mail'}
    <div class="inv-error" role="alert">
      <span>{eventEditor.error}</span>
      <button aria-label="Dismiss" onclick={() => (eventEditor.error = null)}>×</button>
    </div>
  {/if}
{/if}

<style>
  .inv-error {
    display: flex;
    gap: 8px;
    margin: -4px 16px 8px;
    font-size: 12px;
    color: var(--color-error);
  }

  .inv-error span {
    flex: 1;
  }

  .inv-error button {
    border: none;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .invite {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 16px 8px;
    padding: 8px 10px 8px 12px;
    border: 1px solid var(--accent-border);
    border-radius: 8px;
    background: var(--accent-dim);
    color: var(--text-primary);
    font-size: 12.5px;
    flex-shrink: 0;
  }

  .invite.cancelled {
    border-color: color-mix(in srgb, var(--color-error) 45%, transparent);
    background: color-mix(in srgb, var(--color-error) 10%, transparent);
  }

  .inv-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .inv-sub {
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .inv-sub.warn {
    color: var(--color-warning);
  }

  .inv-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }

  .inv-state {
    color: var(--text-secondary);
    margin-right: 2px;
  }

  .inv-btn {
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }

  .inv-btn:hover {
    background: var(--bg-overlay);
  }

  .inv-btn.primary {
    display: flex;
    align-items: center;
    gap: 6px;
    border-color: var(--accent);
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .inv-btn.primary:hover {
    background: color-mix(in srgb, var(--accent) 88%, black);
  }

  .inv-btn.on {
    border-color: var(--accent);
    color: var(--accent);
    font-weight: 600;
  }

  .inv-btn.icon {
    padding: 0 8px;
    display: flex;
    align-items: center;
  }
</style>
