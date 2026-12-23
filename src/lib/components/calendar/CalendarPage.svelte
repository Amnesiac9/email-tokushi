<script lang="ts">
  // The Calendar view: sidebar (mini month, calendars) and the day / week /
  // month grid, over the mail panes.
  import CalendarSidebar from './CalendarSidebar.svelte';
  import CalendarHeader from './CalendarHeader.svelte';
  import TimeGrid from './TimeGrid.svelte';
  import MonthView from './MonthView.svelte';
  import CalendarSearch from './CalendarSearch.svelte';
  import EventPeek from './EventPeek.svelte';
  import EventEditor from './EventEditor.svelte';
  import QuickCreate from './QuickCreate.svelte';
  import AskScope from './AskScope.svelte';
  import SendMeeting from './SendMeeting.svelte';
  import CalendarDialog from './CalendarDialog.svelte';
  import { eventEditor } from '$lib/stores/eventEditor.svelte';
  import { undoStore } from '$lib/stores/undo.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import type { CalendarView } from '$lib/calendar/dates';

  const VIEW_KEYS: CalendarView[] = ['day', 'workweek', 'week', 'month'];

  function onKeydown(e: KeyboardEvent) {
    if (uiStore.settingsOpen || eventEditor.ask || eventEditor.answer || eventEditor.confirming || eventEditor.moving) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName))) return;
    const ctrl = (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;
    // Ctrl+N: new event.  Ctrl+Z: undo (a delete).
    if (ctrl && e.key.toLowerCase() === 'n') {
      e.preventDefault();
      eventEditor.openNew();
      return;
    }
    if (ctrl && e.key.toLowerCase() === 'z') {
      e.preventDefault();
      undoStore.undo();
      return;
    }
    if (eventEditor.form) return;
    if (e.key === 'Escape' && calendarStore.peek) {
      calendarStore.closePeek();
      return;
    }
    if (e.key === 'Escape' && calendarStore.searchShown && !document.querySelector('[role="menu"], [role="dialog"]')) {
      calendarStore.clearSearch();
      return;
    }
    // Ctrl+Alt+1–4: Day, Work week, Week, Month (as in Outlook).
    if ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && /^[1-4]$/.test(e.key)) {
      e.preventDefault();
      calendarStore.setView(VIEW_KEYS[Number(e.key) - 1]);
      return;
    }
    // Alt+← / Alt+→: previous / next.
    if (e.altKey && !e.ctrlKey && !e.metaKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
      e.preventDefault();
      calendarStore.step(e.key === 'ArrowLeft' ? -1 : 1);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="calendar-page" class:no-sidebar={calendarStore.sidebarCollapsed}>
  <aside class="cal-sidebar" inert={calendarStore.sidebarCollapsed}>
    <CalendarSidebar />
  </aside>
  <section class="cal-main">
    <CalendarHeader />
    {#if calendarStore.searchShown}
      <CalendarSearch />
    {:else if calendarStore.view === 'month'}
      <MonthView />
    {:else}
      <TimeGrid />
    {/if}
    {#if eventEditor.form}
      <EventEditor />
    {/if}

    {#if eventEditor.error || undoStore.error || undoStore.toast}
      <div class="notices">
        {#each [eventEditor.error, undoStore.error].filter(Boolean) as message (message)}
          <div class="notice error" role="alert">
            <span>{message}</span>
            <button aria-label="Dismiss" onclick={() => { eventEditor.error = null; undoStore.error = null; }}>×</button>
          </div>
        {/each}
        {#if undoStore.toast}
          <div class="notice" role="status">
            <span>{undoStore.toast.label}</span>
            <button class="undo" disabled={undoStore.busy} onclick={() => undoStore.undo()}>Undo <kbd>Ctrl+Z</kbd></button>
            <button aria-label="Dismiss" onclick={() => undoStore.dismiss()}>×</button>
          </div>
        {/if}
      </div>
    {/if}
  </section>
</div>

{#if eventEditor.quick}
  <QuickCreate />
{/if}

{#if eventEditor.ask}
  <AskScope />
{/if}

{#if eventEditor.moving || (eventEditor.confirming && eventEditor.form)}
  <SendMeeting />
{/if}

{#if calendarStore.dialog}
  <CalendarDialog />
{/if}

{#if calendarStore.peek}
  <EventPeek />
{/if}

<style>
  .calendar-page {
    position: absolute;
    inset: 0 0 0 var(--rail-w, 0px);
    /* Above the mail panes' resizers (10); dialogs and menus stay on top. */
    z-index: 30;
    display: grid;
    grid-template-columns: 240px minmax(0, 1fr);
    background: var(--bg-base);
    /* The sidebar slides open and shut. */
    transition: grid-template-columns 200ms ease;
  }

  .calendar-page.no-sidebar {
    grid-template-columns: 0px minmax(0, 1fr);
  }

  @media (prefers-reduced-motion: reduce) {
    .calendar-page { transition: none; }
  }

  .cal-sidebar {
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border-subtle);
  }
  /* Its content keeps its width while the column slides (cut off, not squeezed), */
  .cal-sidebar > :global(*) { min-width: 240px; }
  /* and it's hidden once shut (it shows at once when opening). */
  .no-sidebar .cal-sidebar {
    visibility: hidden;
    transition: visibility 0s 200ms;
  }

  .cal-main {
    position: relative;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .notices {
    position: absolute;
    left: 16px;
    bottom: 16px;
    z-index: 50;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 480px;
  }

  .notice {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 8px 7px 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md);
    font-size: 12.5px;
    color: var(--text-primary);
  }

  .notice.error {
    border-color: color-mix(in srgb, var(--color-error) 50%, transparent);
  }

  .notice span {
    flex: 1;
  }

  .notice button {
    border: none;
    background: none;
    color: var(--text-secondary);
    font: inherit;
    cursor: pointer;
  }

  .notice .undo {
    padding: 3px 8px;
    border-radius: 4px;
    background: var(--accent-dim);
    color: var(--accent);
    font-weight: 600;
  }

  .notice .undo kbd {
    font-family: inherit;
    font-weight: 400;
    opacity: 0.7;
  }
</style>
