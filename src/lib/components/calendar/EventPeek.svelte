<script lang="ts">
  // The card that opens beside a clicked event.
  import { settingsStore } from '$lib/stores/settings.svelte';
  import Icon from '../ui/Icon.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { openEmailLink } from '$lib/links';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { describeWhen } from '$lib/calendar/dates';
  import { eventTitle, RESPONSE_LABELS, SHOW_AS_LABELS } from '$lib/calendar/eventStyle';
  import type { Attendee, ResponseStatus } from '$lib/api';

  // Wider with larger text (Appearance → Text size).
  const WIDTH = $derived(Math.round(340 * settingsStore.general.textScale));
  const GAP = 8;

  const peek = $derived(calendarStore.peek!);
  const event = $derived(peek.event);
  const calendar = $derived(calendarStore.calendarOf(event));
  const account = $derived(accountStore.accounts.find(a => a.id === event.account_id));
  const color = $derived(calendarStore.colorOf(event));

  let card = $state<HTMLDivElement | null>(null);
  let pos = $state({ left: -9999, top: 0 });

  // Beside the event (right if it fits, else left), kept on screen.
  $effect(() => {
    const { rect } = peek;
    if (!card) return;
    const height = card.offsetHeight;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    let left = rect.right + GAP;
    if (left + WIDTH > vw - GAP) left = rect.left - GAP - WIDTH;
    if (left < GAP) left = Math.max(GAP, Math.min(vw - WIDTH - GAP, rect.left));
    const top = Math.max(GAP, Math.min(rect.top, vh - height - GAP));
    pos = { left, top };
  });

  function onWindowPointerDown(e: PointerEvent) {
    if (card && !card.contains(e.target as Node)) calendarStore.closePeek();
  }

  const joinLabel = $derived.by(() => {
    const url = event.online_url ?? '';
    if (/teams\.microsoft\.com|teams\.live\.com/i.test(url)) return 'Join Teams meeting';
    if (/meet\.google\.com/i.test(url)) return 'Join Google Meet';
    if (/zoom\.us/i.test(url)) return 'Join Zoom meeting';
    return 'Join online meeting';
  });

  const ORDER: ResponseStatus[] = ['organizer', 'accepted', 'tentative', 'declined', 'not_responded', 'none'];
  const people = $derived(
    [...event.attendees]
      .filter(a => a.kind !== 'resource')
      .sort((a, b) => ORDER.indexOf(a.response) - ORDER.indexOf(b.response)),
  );

  const responseSummary = $derived.by(() => {
    const count = (r: ResponseStatus) => people.filter(a => a.response === r).length;
    const parts = [
      [count('accepted'), 'accepted'],
      [count('tentative'), 'tentative'],
      [count('declined'), 'declined'],
      [count('not_responded') + count('none'), "didn't respond"],
    ] as const;
    return parts.filter(([n]) => n > 0).map(([n, label]) => `${n} ${label}`).join(', ');
  });

  function reminderLabel(minutes: number): string {
    if (minutes === 0) return 'At the start';
    if (minutes % 10080 === 0) return `${minutes / 10080} week${minutes === 10080 ? '' : 's'} before`;
    if (minutes % 1440 === 0) return `${minutes / 1440} day${minutes === 1440 ? '' : 's'} before`;
    if (minutes % 60 === 0) return `${minutes / 60} hour${minutes === 60 ? '' : 's'} before`;
    return `${minutes} minutes before`;
  }

  function responseIcon(a: Attendee): string {
    return { organizer: '★', accepted: '✓', tentative: '?', declined: '✕', not_responded: '', none: '' }[a.response];
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onresize={() => calendarStore.closePeek()} />

<div
  class="peek"
  bind:this={card}
  role="dialog"
  aria-label={eventTitle(event)}
  style:left="{pos.left}px"
  style:top="{pos.top}px"
  style:width="{WIDTH}px"
  style:--ev={color}
>
  <div class="peek-head">
    <span class="stripe"></span>
    <h2 class:struck={event.is_cancelled || event.my_response === 'declined'}>{eventTitle(event)}</h2>
    <button class="close" aria-label="Close" onclick={() => calendarStore.closePeek()}>
      <Icon name="close" size={14} />
    </button>
  </div>

  {#if event.is_cancelled}
    <p class="banner">This event was cancelled.</p>
  {/if}

  <div class="rows">
    <div class="row">
      <Icon name="clock" size={14} />
      <div>
        <div>{describeWhen(event)}</div>
        {#if event.series_id}
          <div class="sub"><Icon name="repeat" size={11} /> Repeats</div>
        {/if}
      </div>
    </div>

    {#if event.location}
      <div class="row">
        <Icon name="mapPin" size={14} />
        <div class="wrap">{event.location}</div>
      </div>
    {/if}

    {#if event.online_url}
      <div class="row">
        <Icon name="video" size={14} />
        <button class="join" onclick={() => openEmailLink(event.online_url!, event.account_id, joinLabel)}>{joinLabel}</button>
      </div>
    {/if}

    {#if event.organizer && !event.is_organizer}
      <div class="row">
        <Icon name="users" size={14} />
        <div>
          <div>{event.organizer.name || event.organizer.address}</div>
          <div class="sub">Organizer{RESPONSE_LABELS[event.my_response] ? ` · You: ${RESPONSE_LABELS[event.my_response].toLowerCase()}` : ''}</div>
        </div>
      </div>
    {/if}

    {#if people.length > 0}
      <div class="row">
        <Icon name="users" size={14} />
        <div class="grow">
          <div>{people.length} {people.length === 1 ? 'attendee' : 'attendees'}</div>
          {#if responseSummary}<div class="sub">{responseSummary}</div>{/if}
          <ul class="people">
            {#each people as a (a.address)}
              <li title={a.address}>
                <span class="resp resp-{a.response}">{responseIcon(a)}</span>
                <span class="who">{a.name || a.address}</span>
                {#if a.kind === 'optional'}<span class="sub">optional</span>{/if}
              </li>
            {/each}
          </ul>
        </div>
      </div>
    {/if}

    {#if event.reminder_minutes !== null}
      <div class="row">
        <Icon name="bell" size={14} />
        <div>{reminderLabel(event.reminder_minutes)}</div>
      </div>
    {/if}

    {#if event.show_as !== 'busy' && SHOW_AS_LABELS[event.show_as]}
      <div class="row muted">
        <span class="show-as show-{event.show_as}"></span>
        <div>Shown as {SHOW_AS_LABELS[event.show_as].toLowerCase()}</div>
      </div>
    {/if}

    {#if event.sensitivity !== 'normal'}
      <div class="row muted">
        <Icon name="lock" size={14} />
        <div>Private</div>
      </div>
    {/if}

    {#if event.categories.length}
      <div class="chips">
        {#each event.categories as name (name)}
          <span class="chip" style:--chip={messageFlagsStore.getTagColor(event.account_id, name)}>{name}</span>
        {/each}
      </div>
    {/if}

    {#if event.preview}
      <p class="preview">{event.preview}</p>
    {/if}
  </div>

  {#if eventEditor.canEdit(event) && eventEditor.isInvite(event) && !event.is_cancelled}
    <div class="actions rsvp" role="group" aria-label="Answer">
      <button class="act" class:chosen={event.my_response === 'accepted'} onclick={() => eventEditor.respond(event, 'accept')}>
        <Icon name="check" size={13} /> Accept
      </button>
      <button class="act" class:chosen={event.my_response === 'tentative'} onclick={() => eventEditor.respond(event, 'tentative')}>
        Tentative
      </button>
      <button class="act" class:chosen={event.my_response === 'declined'} onclick={() => eventEditor.openAnswer(event, 'decline')}>
        Decline
      </button>
      <button
        class="act more"
        aria-label="More answers"
        title="More answers"
        onclick={(e) => contextMenu.open(e, [
          { label: 'Answer with a note…', icon: 'reply', action: () => eventEditor.openAnswer(event, 'accept') },
          { label: 'Propose a new time…', icon: 'clock', action: () => eventEditor.openAnswer(event, 'tentative', true) },
          { kind: 'separator' },
          { label: 'Edit my reminder and categories…', icon: 'pencil', action: () => eventEditor.requestEdit(event) },
        ])}
      ><Icon name="more" size={13} /></button>
    </div>
  {:else if eventEditor.canEdit(event)}
    <div class="actions">
      <button class="act" onclick={() => eventEditor.requestEdit(event)}><Icon name="pencil" size={13} /> Edit</button>
      <button class="act danger" onclick={() => eventEditor.requestDelete(event)}>
        <Icon name="trash" size={13} /> {event.is_organizer && event.attendees.length > 0 ? 'Cancel meeting' : 'Delete'}
      </button>
    </div>
  {/if}

  <div class="foot">
    <span class="cal-dot"></span>
    <span class="cal-name">{calendar?.name ?? 'Calendar'}</span>
    {#if account}<span class="sub">· {accountStore.name(account)}</span>{/if}
  </div>
</div>

<style>
  .peek {
    position: fixed;
    z-index: 60;
    max-height: calc(100vh - 16px);
    display: flex;
    flex-direction: column;
    background: var(--bg-elevated);
    border: 1px solid var(--border-muted);
    border-radius: 10px;
    box-shadow: var(--shadow-md);
    color: var(--text-primary);
    font-size: calc(12.5px * var(--text-scale));
    overflow: hidden;
  }

  .peek-head {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 14px 10px 6px 14px;
  }

  .stripe {
    width: 4px;
    align-self: stretch;
    min-height: 20px;
    border-radius: 2px;
    background: var(--ev);
    flex-shrink: 0;
  }

  h2 {
    flex: 1;
    margin: 0;
    font-size: calc(15px * var(--text-scale));
    font-weight: 600;
    line-height: calc(20px * var(--text-scale));
    overflow-wrap: anywhere;
  }

  h2.struck {
    text-decoration: line-through;
    color: var(--text-secondary);
  }

  .close {
    width: 26px;
    height: 26px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
    flex-shrink: 0;
  }

  .close:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .banner {
    margin: 4px 14px 2px;
    padding: 6px 10px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--color-error) 14%, transparent);
    color: var(--text-primary);
  }

  .rows {
    padding: 6px 14px 12px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .row {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    line-height: calc(17px * var(--text-scale));
    color: var(--text-primary);
  }

  .row > :global(.icon) {
    margin-top: 1.5px;
    color: var(--text-tertiary);
  }

  .row.muted {
    color: var(--text-secondary);
  }

  .grow {
    flex: 1;
    min-width: 0;
  }

  .wrap {
    overflow-wrap: anywhere;
  }

  .sub {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: calc(11.5px * var(--text-scale));
    color: var(--text-tertiary);
  }

  .join {
    height: 26px;
    padding: 0 12px;
    border: none;
    border-radius: 6px;
    background: var(--accent);
    color: var(--on-accent);
    font: inherit;
    font-size: calc(12px * var(--text-scale));
    font-weight: 600;
    cursor: pointer;
  }

  .join:hover {
    background: var(--accent-hover);
  }

  .people {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    max-height: 132px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .people li {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .who {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .resp {
    width: 14px;
    flex-shrink: 0;
    text-align: center;
    font-size: calc(11px * var(--text-scale));
    font-weight: 700;
    color: var(--text-tertiary);
  }

  .resp-accepted { color: var(--color-success); }
  .resp-declined { color: var(--color-error); }
  .resp-tentative { color: var(--color-warning); }
  .resp-organizer { color: var(--accent); }

  .show-as {
    width: 14px;
    height: 14px;
    margin-top: 1.5px;
    border-radius: 3px;
    flex-shrink: 0;
    border: 1.5px solid var(--ev);
  }

  .show-tentative {
    background: repeating-linear-gradient(135deg, transparent 0 3px, var(--ev) 3px 5px);
  }

  .show-away {
    background: #8b5fc9;
    border-color: #8b5fc9;
  }

  .show-working_elsewhere {
    border-style: dotted;
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding-left: 24px;
  }

  .chip {
    padding: 1px 8px;
    border-radius: 10px;
    font-size: calc(11px * var(--text-scale));
    background: color-mix(in srgb, var(--chip) 22%, transparent);
    border: 1px solid color-mix(in srgb, var(--chip) 45%, transparent);
  }

  .preview {
    margin: 0;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--bg-inset);
    color: var(--text-secondary);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 8;
    line-clamp: 8;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .actions {
    display: flex;
    gap: 6px;
    padding: 0 14px 12px;
  }

  .act {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: calc(12px * var(--text-scale));
    cursor: pointer;
  }

  .act:hover {
    background: var(--bg-overlay);
  }

  .act.danger {
    color: var(--color-error);
  }

  .act.chosen {
    border-color: var(--accent);
    background: var(--accent-dim);
    color: var(--accent);
    font-weight: 600;
  }

  .act.more {
    padding: 0 8px;
  }

  .foot {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 14px;
    border-top: 1px solid var(--border-subtle);
    font-size: calc(12px * var(--text-scale));
    color: var(--text-secondary);
    min-width: 0;
  }

  .cal-dot {
    width: 10px;
    height: 10px;
    border-radius: 3px;
    background: var(--ev);
    flex-shrink: 0;
  }

  .cal-name {
    white-space: nowrap;
  }

  .foot .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
