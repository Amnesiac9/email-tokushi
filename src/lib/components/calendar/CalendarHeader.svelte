<script lang="ts">
  import Icon from '../ui/Icon.svelte';
  import CalendarFilter from './CalendarFilter.svelte';
  import CalendarSearchBox from './CalendarSearchBox.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { viewTitle, type CalendarView } from '$lib/calendar/dates';

  const VIEWS: { view: CalendarView; label: string; key: string }[] = [
    { view: 'day', label: 'Day', key: 'Ctrl+Alt+1' },
    { view: 'workweek', label: 'Work week', key: 'Ctrl+Alt+2' },
    { view: 'week', label: 'Week', key: 'Ctrl+Alt+3' },
    { view: 'month', label: 'Month', key: 'Ctrl+Alt+4' },
  ];

  const title = $derived(viewTitle(calendarStore.view, calendarStore.days, calendarStore.anchor));

  // The search box folds to an icon when the header runs out of room (the
  // date never gives way to it), and comes back once there's room to spare.
  let header = $state<HTMLElement | null>(null);
  let spacer = $state<HTMLElement | null>(null);
  let compactSearch = $state(false);
  /** Free space needed to bring the box back: its least width less the icon's, and a margin. */
  const ROOM_FOR_BOX = 160;
  let frame = 0;

  function fit() {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      if (!header || !spacer) return;
      if (!compactSearch && header.scrollWidth > header.clientWidth + 1) compactSearch = true;
      else if (compactSearch && spacer.clientWidth >= ROOM_FOR_BOX) compactSearch = false;
    });
  }

  $effect(() => {
    if (!header || !spacer) return;
    const ro = new ResizeObserver(fit);
    ro.observe(header);
    ro.observe(spacer);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(frame);
    };
  });

  // A longer title (another view or date) may not fit beside the box.
  $effect(() => {
    void title;
    void compactSearch;
    fit();
  });
  const stepLabel = $derived(
    { day: 'day', workweek: 'week', week: 'week', month: 'month' }[calendarStore.view],
  );
</script>

<header class="cal-header" bind:this={header}>
  <button
    class="icon-btn"
    title={calendarStore.sidebarCollapsed ? 'Show sidebar' : 'Hide sidebar'}
    aria-label={calendarStore.sidebarCollapsed ? 'Show sidebar' : 'Hide sidebar'}
    onclick={() => (calendarStore.sidebarCollapsed = !calendarStore.sidebarCollapsed)}
  >
    <Icon name="panelLeft" size={15} />
  </button>

  <button class="today-btn" onclick={() => calendarStore.today()}>Today</button>

  <div class="steps">
    <button class="icon-btn" title="Previous {stepLabel} (Alt+←)" aria-label="Previous {stepLabel}" onclick={() => calendarStore.step(-1)}>
      <Icon name="chevronLeft" size={16} />
    </button>
    <button class="icon-btn" title="Next {stepLabel} (Alt+→)" aria-label="Next {stepLabel}" onclick={() => calendarStore.step(1)}>
      <Icon name="chevronRight" size={16} />
    </button>
  </div>

  <h1 class="range-title" class:keep-width={!compactSearch}>{title}</h1>

  <div class="spacer" bind:this={spacer}></div>

  <CalendarSearchBox compact={compactSearch} />
  <CalendarFilter />

  <div class="views" role="radiogroup" aria-label="View">
    {#each VIEWS as v (v.view)}
      <button
        class="view-btn"
        class:active={calendarStore.view === v.view}
        role="radio"
        aria-checked={calendarStore.view === v.view}
        title="{v.label} ({v.key})"
        onclick={() => calendarStore.setView(v.view)}
      >{v.label}</button>
    {/each}
  </div>

  <button
    class="icon-btn"
    title="Sync calendars"
    aria-label="Sync calendars"
    disabled={calendarStore.isSyncing()}
    onclick={() => calendarStore.syncNow()}
  >
    <span class:spin={calendarStore.isSyncing()}><Icon name="refresh" size={14} /></span>
  </button>
</header>

<style>
  .cal-header {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 48px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .icon-btn {
    width: 30px;
    height: 30px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .icon-btn:hover:not(:disabled) {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .icon-btn:disabled {
    cursor: default;
  }

  .today-btn {
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: 12.5px;
    font-weight: 500;
    cursor: pointer;
  }

  .today-btn:hover {
    background: var(--bg-overlay);
  }

  .steps {
    display: flex;
  }

  .range-title {
    margin: 0 0 0 4px;
    font-size: 15px;
    font-weight: 600;
    color: var(--text-primary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Buttons keep their size; beside the full search box the date keeps its
     width too, so the box gives way (and folds to an icon) first. */
  .icon-btn,
  .today-btn,
  .steps,
  .views { flex-shrink: 0; }
  .range-title { min-width: 0; }
  .range-title.keep-width { flex-shrink: 0; }

  .spacer {
    flex: 1;
  }

  .views {
    display: flex;
    padding: 2px;
    gap: 2px;
    border-radius: 7px;
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
  }

  .view-btn {
    height: 24px;
    padding: 0 10px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
    white-space: nowrap;
  }

  .view-btn:hover {
    color: var(--text-primary);
  }

  .view-btn.active {
    background: var(--bg-surface);
    color: var(--text-primary);
    font-weight: 500;
    box-shadow: var(--shadow-sm);
  }

  .spin {
    display: flex;
    animation: spin 0.9s linear infinite;
  }

  @keyframes spin {
    to { transform: rotate(360deg); }
  }

  @media (max-width: 900px) {
    .view-btn { padding: 0 7px; }
  }
</style>
