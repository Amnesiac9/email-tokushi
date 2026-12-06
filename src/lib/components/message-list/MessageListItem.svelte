<script lang="ts">
  import type { MessageSummary, Response, SearchHit } from '$lib/api';
  import Marked from '$lib/components/ui/Marked.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import TagPopover from './TagPopover.svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import { initials, softColor } from '$lib/avatars';
  import { formatListDate } from '$lib/messageList';
  import { clock } from '$lib/stores/clock.svelte';

  let {
    message,
    selected    = false,
    hasDraft    = false,
    unread,
    threadCount = 1,
    expandable,
    expanded    = false,
    gutter      = false,
    ontoggle,
    oncontextmenu,
    folderLabel,
    accountId,
    onclick,
    highlight = [],
    hit,
  }: {
    message:    MessageSummary;
    selected?:  boolean;
    hasDraft?:  boolean;
    /** Bold with a dot; defaults to the message's own state (a conversation
     *  row passes whether any of its messages is unread). */
    unread?:    boolean;
    /** Messages in the conversation; more than one shows the expand strip. */
    threadCount?: number;
    /** Shows the expand strip (default: more than one message). */
    expandable?: boolean;
    expanded?:  boolean;
    /** Leave room on the left for the expand strip (conversation view). */
    gutter?:    boolean;
    ontoggle?:  () => void;
    oncontextmenu?: (e: MouseEvent) => void;
    /** Shown in search results, which span folders. */
    folderLabel?: string;
    accountId:  string;
    /** Gets the event so the list can read Shift / Ctrl for multi-select. */
    onclick?:   (e: MouseEvent | KeyboardEvent) => void;
    /** Search results: words to mark. */
    highlight?: string[];
    /** Search results: what matched, where the row wouldn't show it. */
    hit?:       SearchHit;
  } = $props();

  // ── Derived per-message flag state ────────────────────────────────────────
  const isUnread  = $derived(unread ?? !message.is_read);
  const flags     = $derived(messageFlagsStore.getFlags(message.id));
  // A conversation row is pinned when any of its messages is.
  const isPinned  = $derived(messageStore.rowOf(message.id)?.pinned ?? flags.isPinned);
  const flagState = $derived(flags.flagState);
  const hasTags   = $derived(flags.tags.length > 0);
  /** Tags as chips before the preview (else the tag icon shows them). */
  const tagChips  = $derived(settingsStore.general.tagStyle === 'chips');

  // Tag defs for the applied tags (for tooltip + icon colour)
  const appliedTagDefs = $derived(
    flags.tags.map(name => ({
      name,
      color: messageFlagsStore.getTagColor(accountId, name),
    }))
  );

  // Latest tag = last in the array (most recently added)
  const latestTagDef  = $derived(appliedTagDefs.at(-1));
  const multipleTagDefs = $derived(appliedTagDefs.length > 1 ? appliedTagDefs : []);

  // ── Tag popover / tooltip state ───────────────────────────────────────────
  let showTagPopover  = $state(false);
  let showTagTooltip  = $state(false);
  let tagBtnEl        = $state<HTMLButtonElement | null>(null);

  // Fixed position for the tag tooltip (so it escapes the scroll container)
  let tooltipPos = $state<{ top: number; right: number } | null>(null);

  function onTagBtnEnter() {
    if (showTagPopover || !hasTags || tagChips) return;
    const rect = tagBtnEl?.getBoundingClientRect();
    if (!rect) return;
    tooltipPos = { top: rect.top - 4, right: window.innerWidth - rect.right };
    showTagTooltip = true;
  }

  function onTagBtnLeave() {
    showTagTooltip = false;
    tooltipPos     = null;
  }

  /** Reading pane set to Fill: one line per message across the full width. */
  const wide = $derived(settingsStore.general.readingPane === 'fill');

  /** "You replied on Mon 12/1, 3:04 PM." */
  function responseLabel(r: Response): string {
    const when = new Date(r.date).toLocaleString([], { weekday: 'short', month: 'numeric', day: 'numeric', hour: 'numeric', minute: '2-digit' });
    return `You ${r.kind === 'forwarded' ? 'forwarded' : 'replied to'} this message on ${when}.`;
  }

  const dateLabel = $derived(formatListDate(message.date, settingsStore.general.dateFormat, clock.today));

  function onPin(e: MouseEvent) {
    e.stopPropagation();
    messageStore.togglePinRow(message.id);
  }

  function onFlag(e: MouseEvent) {
    e.stopPropagation();
    messageFlagsStore.cycleFlag(message.id);
  }

  function onDelete(e: MouseEvent) {
    e.stopPropagation();
    messageStore.removeRow(message.id);
  }

  function onToggle(e: MouseEvent) {
    e.stopPropagation();
    ontoggle?.();
  }

  function onTagBtn(e: MouseEvent) {
    e.stopPropagation();
    showTagTooltip = false;
    showTagPopover = !showTagPopover;
  }
</script>

<div
  class="msg-item"
  class:selected
  class:unread={isUnread}
  class:gutter
  class:pinned={isPinned}
  class:flagged={flagState === 'flagged'}
  class:compact={settingsStore.general.compactList}
  class:avatars={settingsStore.general.senderAvatars}
  class:wide
  style:--preview-lines={settingsStore.general.previewLines}
  style:--time-w={settingsStore.general.dateFormat === 'absolute' ? '17ch' : '12.5ch'}
  role="button"
  tabindex="0"
  {onclick}
  {oncontextmenu}
  onkeydown={(e) => e.key === 'Enter' && onclick?.(e)}
>
  <!-- Unread dot (a pinned row's pin shows lit on the right) -->
  <span class="msg-unread-dot"></span>

  {#if expandable ?? threadCount > 1}
    <!-- Full-height strip on the left: show / hide the conversation's messages -->
    <button
      class="msg-thread-toggle"
      class:expanded
      title={expanded ? 'Hide conversation' : threadCount > 1 ? `Show all ${threadCount} messages in this conversation` : 'Show the conversation and its draft'}
      aria-label={expanded ? 'Hide conversation' : 'Show conversation'}
      aria-expanded={expanded}
      onclick={onToggle}
      type="button"
    >
      <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
        <path d="m9 6 6 6-6 6"/>
      </svg>
    </button>
  {/if}

  {#if settingsStore.general.senderAvatars}
    <span class="msg-avatar">
      <Avatar
        text={initials(message.from_name, message.from_address)}
        color={softColor(message.from_address || message.from_name)}
        size={wide ? (settingsStore.general.compactList ? 20 : 24) : settingsStore.general.compactList ? 26 : 32}
      />
    </span>
  {/if}

  <span class="msg-sender"><Marked text={message.from_name || message.from_address} words={highlight} /></span>

  <!-- Time group: actions + draft badge + time -->
  <div class="msg-time-group">

    <!-- Pin button -->
    <button
      class="msg-action-btn"
      class:pin-active={isPinned}
      title={isPinned ? 'Unpin' : 'Pin to top'}
      onclick={onPin}
      type="button"
    >
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <line x1="12" y1="17" x2="12" y2="22"/>
        <path d="M5 17h14v-1.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V6h1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4h1v4.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24Z"/>
      </svg>
    </button>

    <!-- Tag button — hover shows tag panel, click opens popover -->
    <button
      bind:this={tagBtnEl}
      class="msg-action-btn"
      class:has-tags={hasTags && !tagChips}
      class:multi-tags={multipleTagDefs.length > 0 && !tagChips}
      title={tagChips ? 'Tags' : hasTags ? undefined : 'Add tag'}
      onclick={onTagBtn}
      onmouseenter={onTagBtnEnter}
      onmouseleave={onTagBtnLeave}
      type="button"
    >
      <svg
        width={multipleTagDefs.length > 0 && !tagChips ? 10 : 12}
        height={multipleTagDefs.length > 0 && !tagChips ? 10 : 12}
        viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"
        stroke-linecap="round" stroke-linejoin="round"
        style={latestTagDef && !tagChips ? `color:${latestTagDef.color}` : undefined}
      >
        <path d="M12 2H2v10l9.29 9.29a1 1 0 0 0 1.41 0l7.29-7.29a1 1 0 0 0 0-1.41Z"/>
        <path d="M7 7h.01"/>
      </svg>
      {#if multipleTagDefs.length > 0 && !tagChips}
        <span class="tag-dots-row">
          {#each appliedTagDefs.slice(0, 4) as def (def.name)}
            <span class="tag-dot-tiny" style="background:{def.color}"></span>
          {/each}
          {#if appliedTagDefs.length > 4}
            <span class="tag-dot-overflow">+</span>
          {/if}
        </span>
      {/if}
    </button>

    <!-- Flag button -->
    <button
      class="msg-action-btn"
      class:flag-flagged={flagState === 'flagged'}
      class:flag-done={flagState === 'done'}
      title={flagState === null ? 'Flag' : flagState === 'flagged' ? 'Mark done' : 'Unflag'}
      onclick={onFlag}
      type="button"
    >
      {#if flagState === 'done'}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <polyline points="20 6 9 17 4 12"/>
        </svg>
      {:else}
        <svg width="12" height="12" viewBox="0 0 24 24" fill={flagState === 'flagged' ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"/>
        </svg>
      {/if}
    </button>

    {#if wide}
      <!-- One line per message: every mark has its own slot, shown or not, so they line up row to row. -->
      <span class="msg-slot msg-draft-mark" title={hasDraft ? 'Draft reply in progress' : undefined}>
        {#if hasDraft}<Icon name="draft" size={11} />{/if}
      </span>
    {:else if hasDraft}
      <span class="msg-draft-badge" title="Draft reply in progress">
        <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/>
          <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>
        </svg>
        Draft
      </span>
    {/if}
    {#if message.response || wide}
      <span class="msg-slot msg-response" title={message.response ? responseLabel(message.response) : undefined}>
        {#if message.response}<Icon name={message.response.kind === 'forwarded' ? 'forward' : 'reply'} size={11} />{/if}
      </span>
    {/if}
    {#if message.has_attachments || wide}
      <span class="msg-slot msg-attachment" title={message.has_attachments ? 'Has attachments' : undefined}>
        {#if message.has_attachments}<Icon name="paperclip" size={11} />{/if}
      </span>
    {/if}
    <span class="msg-time" title={new Date(message.date).toLocaleString()}>{dateLabel}</span>
  </div>

  <span class="msg-subject">
    {#if threadCount > 1}<span class="msg-thread-count" title="{threadCount} messages in this conversation">{threadCount}</span>{/if}<Marked text={message.subject || '(no subject)'} words={highlight} />
  </span>
  <span class="msg-preview">
    {#if folderLabel}<span class="msg-folder">{folderLabel}</span>{/if}{#if tagChips}{#each appliedTagDefs as def (def.name)}<span
      class="msg-tag-chip" style:--tag={def.color} title="Tag: {def.name}">{def.name}</span>{/each}{/if}{#if hit?.kind === 'body'}<span
      class="msg-hit-label">In the message:</span><Marked text={hit.text} words={highlight} />{:else if hit?.kind === 'to' || hit?.kind === 'cc'}<span
      class="msg-hit-label">{hit.kind === 'to' ? 'To' : 'Cc'}:</span><span class="msg-hit-text"><Marked text={hit.text} words={highlight} /></span> <Marked
      text={message.preview} words={highlight} />{:else}<Marked text={message.preview} words={highlight} />{/if}
  </span>
  {#if hit?.kind === 'attachment'}
    <span class="msg-files">
      {#each hit.attachments as name (name)}
        <span class="msg-file" title={name}><Icon name="paperclip" size={10} /><Marked text={name} words={highlight} /></span>
      {:else}
        <span class="msg-file pending" title="The file names show once the message has been opened"><Icon name="paperclip" size={10} />Attachments</span>
      {/each}
    </span>
  {/if}

  <!-- Full-height delete strip on the right edge -->
  <button
    class="msg-delete-strip"
    title="Delete"
    aria-label="Delete"
    onclick={onDelete}
    type="button"
  >
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
      <path d="M3 6h18"/>
      <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/>
      <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>
    </svg>
  </button>
</div>

<!-- Tag popover (opens on click) -->
{#if showTagPopover && tagBtnEl}
  <TagPopover
    targets={[{ id: message.id, accountId }]}
    anchorEl={tagBtnEl}
    onclose={() => (showTagPopover = false)}
  />
{/if}

<!-- Tag hover tooltip (shows applied tags on hover; pointer-events:none) -->
{#if showTagTooltip && hasTags && tooltipPos}
  <div
    class="tag-hover-panel"
    style="top:{tooltipPos.top}px; right:{tooltipPos.right}px"
  >
    {#each appliedTagDefs as def (def.name)}
      <span class="tag-hover-pill">
        <span class="tag-hover-dot" style="background:{def.color}"></span>
        {def.name}
      </span>
    {/each}
  </div>
{/if}

<style>
  /* ── Search results: what matched ── */
  .msg-hit-label {
    margin-right: 4px;
    color: var(--text-secondary);
    font-weight: var(--weight-medium);
  }

  .msg-hit-text { color: var(--text-secondary); }

  .msg-files {
    grid-column: 2 / 4;
    grid-row: 4;
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 3px;
  }

  .msg-item.avatars .msg-files { grid-column: 2 / 4; }

  .msg-file {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    padding: 1px 7px;
    border: 1px solid var(--border-muted);
    border-radius: 4px;
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    line-height: 16px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .msg-file.pending { font-style: italic; color: var(--text-tertiary); }

  /* ── Sender icons (Settings → Appearance → Sender icons) ──
     The icon takes the unread dot's column; the dot (or pin) moves into the
     left margin, centred in the conversation strip when there is one. */
  .msg-item.avatars {
    grid-template-columns: auto 1fr auto;
    padding-left: 20px;
  }
  .msg-item.avatars.gutter { padding-left: 26px; }
  .msg-item.avatars .msg-sender { grid-column: 2; }
  .msg-item.avatars .msg-time-group { grid-column: 3; }
  .msg-item.avatars .msg-subject,
  .msg-item.avatars .msg-preview { grid-column: 2 / 4; }

  .msg-item.avatars .msg-unread-dot {
    /* (Out of the grid: placed against the row, not a grid cell.) */
    grid-row: auto;
    grid-column: auto;
    position: absolute;
    z-index: 1;
    top: 10px;
    left: 10px;
    transform: translateX(-50%);
    pointer-events: none;
  }
  .msg-item.avatars.gutter .msg-unread-dot { left: 11px; }
  .msg-item.avatars.compact .msg-unread-dot { top: 6px; }

  .msg-avatar {
    grid-column: 1;
    grid-row: 1 / 4;
    align-self: start;
    display: flex;
    margin-top: 1px;
  }

  /* ── Reading pane set to Fill: one line per message (Settings → Appearance) ──
     Sender, subject, preview and time side by side; the subject takes what
     it needs up to 40%, the preview the rest. */
  .msg-item.wide {
    grid-template-columns: 10px minmax(120px, 220px) fit-content(40%) minmax(0, 1fr) auto;
    grid-template-rows: auto;
    align-items: center;
    column-gap: 14px;
    padding-top: 8px;
    padding-bottom: 8px;
  }
  .msg-item.wide.compact { padding-top: 4px; padding-bottom: 4px; }
  .msg-item.wide.avatars {
    grid-template-columns: auto minmax(120px, 220px) fit-content(40%) minmax(0, 1fr) auto;
  }
  .msg-item.wide .msg-unread-dot { grid-row: 1; align-self: center; margin-top: 0; }
  .msg-item.wide.avatars .msg-unread-dot { top: 50%; transform: translate(-50%, -50%); }
  /* Above a conversation's chevron, which is centred in the strip. */
  .msg-item.wide.avatars:has(> .msg-thread-toggle) .msg-unread-dot { top: 6px; transform: translateX(-50%); }
  .msg-item.wide .msg-avatar { grid-row: 1; align-self: center; margin-top: 0; }
  .msg-item.wide .msg-sender,
  .msg-item.wide.avatars .msg-sender { grid-column: 2; grid-row: 1; }
  .msg-item.wide .msg-subject,
  .msg-item.wide.avatars .msg-subject { grid-column: 3; grid-row: 1; }
  .msg-item.wide .msg-preview,
  .msg-item.wide.avatars .msg-preview {
    grid-column: 4;
    grid-row: 1;
    display: block;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .msg-item.wide .msg-time-group,
  .msg-item.wide.avatars .msg-time-group { grid-column: 5; grid-row: 1; }
  .msg-item.wide .msg-slot {
    width: 16px;
    justify-content: center;
    flex-shrink: 0;
  }
  .msg-item.wide .msg-draft-mark { display: inline-flex; color: var(--accent); }
  /* Wide enough for the longest usual label ("Wed 12:59 PM"), right-aligned. */
  .msg-item.wide .msg-time {
    min-width: var(--time-w);
    margin-left: 4px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .msg-item.wide .msg-files,
  .msg-item.wide.avatars .msg-files { grid-column: 3 / 6; grid-row: 2; }

  /* ── Conversations ── */
  .msg-item.gutter {
    padding-left: 26px;
  }

  .msg-thread-toggle {
    position: absolute;
    top: 0;
    left: 0;
    bottom: 0;
    width: 22px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: none;
    border-right: 1px solid transparent;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
    transition: background 80ms, color 80ms;
  }

  .msg-thread-toggle:hover {
    background: var(--bg-overlay);
    border-right-color: var(--border-subtle);
    color: var(--text-primary);
  }

  .msg-thread-toggle svg {
    transition: transform 120ms;
  }

  .msg-thread-toggle.expanded svg {
    transform: rotate(90deg);
  }

  .msg-thread-toggle.expanded {
    color: var(--accent);
  }

  .msg-thread-count {
    display: inline-block;
    min-width: 16px;
    margin-right: 6px;
    padding: 0 4px;
    border-radius: 8px;
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: 10px;
    font-weight: var(--weight-semibold);
    line-height: 15px;
    text-align: center;
    vertical-align: 1px;
  }

  /* ── Flagged: highlighted (pinned rows only show the pin) ── */
  .msg-item.flagged {
    background: color-mix(in srgb, var(--color-warning) 11%, transparent);
  }
  .msg-item.flagged:hover {
    background: color-mix(in srgb, var(--color-warning) 17%, var(--bg-overlay));
  }
  .msg-item.flagged.selected {
    background: var(--accent-dim);
  }

  /* ── Action buttons ── */
  .msg-action-btn {
    background: none;
    border: none;
    padding: 2px;
    cursor: pointer;
    width: 18px;
    height: 18px;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    opacity: 0;
    transition: opacity 80ms;
  }

  .msg-action-btn svg {
    color: var(--text-tertiary);
    transition: color 80ms;
  }

  .msg-item:hover .msg-action-btn {
    opacity: 1;
  }

  /* Icon-only hover — no button background */
  .msg-action-btn:hover svg {
    color: var(--text-secondary);
  }

  /* Active / state-based always-visible */
  .msg-action-btn.pin-active            { opacity: 1; }
  .msg-action-btn.pin-active svg        { color: var(--accent); }
  .msg-action-btn.pin-active:hover svg  { color: var(--accent-hover); }

  .msg-action-btn.flag-flagged          { opacity: 1; }
  .msg-action-btn.flag-flagged svg      { color: var(--color-warning); }

  .msg-action-btn.flag-done             { opacity: 1; }
  .msg-action-btn.flag-done svg         { color: var(--color-success); }

  .msg-action-btn.has-tags              { opacity: 1; }
  /* icon color comes from inline style when tagged; only set fallback here */
  .msg-action-btn.has-tags svg          { /* color set inline via latestTagDef.color */ }

  /* Multi-tag layout: column to stack icon above dots */
  .msg-action-btn.multi-tags {
    flex-direction: column;
    gap: 2px;
    height: auto;
    min-height: 18px;
    padding-block: 2px;
  }

  .tag-dots-row {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .tag-dot-tiny {
    width: 3px;
    height: 3px;
    border-radius: 50%;
    flex-shrink: 0;
    display: inline-block;
  }

  .tag-dot-overflow {
    font-size: 7px;
    line-height: 1;
    color: var(--text-tertiary);
  }

  .msg-folder {
    display: inline-block;
    max-width: 60%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    margin-right: 6px;
    padding: 0 5px;
    border-radius: 3px;
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: 10px;
    line-height: 16px;
    /* With overflow hidden, an inline-block's baseline is its bottom edge:
       4px under the text's baseline centres it on the line. */
    vertical-align: -4px;
  }

  /* Tags as chips (Settings → Tags in the list: Chips), in the tag's colour. */
  .msg-tag-chip {
    display: inline-block;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    margin-right: 5px;
    padding: 0 7px;
    border: 1px solid color-mix(in srgb, var(--tag) 55%, transparent);
    border-radius: 9px;
    background: color-mix(in srgb, var(--tag) 22%, transparent);
    color: color-mix(in srgb, var(--tag) 45%, var(--text-primary));
    font-size: 10.5px;
    font-weight: var(--weight-medium);
    line-height: 14px;
    /* Centred on the line, as .msg-folder (16px tall with the border). */
    vertical-align: -4px;
  }

  /* ── Delete strip ── */
  .msg-delete-strip {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    width: 28px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: none;
    border-left: 1px solid transparent;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
    opacity: 0;
    transition: opacity 80ms, background 80ms, color 80ms;
  }

  .msg-item:hover .msg-delete-strip,
  .msg-delete-strip:focus-visible {
    opacity: 1;
  }

  .msg-delete-strip:hover {
    background: color-mix(in srgb, var(--color-error) 14%, transparent);
    border-left-color: color-mix(in srgb, var(--color-error) 25%, transparent);
    color: var(--color-error);
  }

  /* ── Time group ── */
  .msg-time-group {
    grid-column: 3;
    grid-row: 1;
    display: flex;
    align-items: center;
    gap: 3px;
    white-space: nowrap;
  }

  /* ── Draft badge ── */
  .msg-attachment,
  .msg-response {
    display: inline-flex;
    color: var(--text-tertiary);
  }

  .msg-draft-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: var(--text-xs);
    color: var(--accent);
    background: var(--accent-dim);
    border: 1px solid var(--accent-border);
    border-radius: 3px;
    padding: 1px 5px;
    line-height: 1.3;
    font-weight: var(--weight-medium);
    margin-left: 2px;
  }

  /* ── Tag hover tooltip ── */
  .tag-hover-panel {
    position: fixed;
    z-index: 400;
    display: flex;
    flex-direction: column;
    gap: 3px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    padding: 5px 8px;
    box-shadow: var(--shadow-md);
    pointer-events: none;
    /* Slide upward from the fixed position */
    transform: translateY(-100%);
  }

  .tag-hover-pill {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: var(--text-xs);
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .tag-hover-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    flex-shrink: 0;
    display: inline-block;
  }
</style>
