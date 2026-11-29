<script lang="ts">
  // The Calendar view: sidebar (mini month, calendars) and the day / week /
  // month grid, over the mail panes.
  import CalendarSidebar from './CalendarSidebar.svelte';
  import CalendarHeader from './CalendarHeader.svelte';
  import TimeGrid from './TimeGrid.svelte';
  import MonthView from './MonthView.svelte';
  import EventPeek from './EventPeek.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import type { CalendarView } from '$lib/calendar/dates';

  const VIEW_KEYS: CalendarView[] = ['day', 'workweek', 'week', 'month'];

  function onKeydown(e: KeyboardEvent) {
    if (uiStore.settingsOpen) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName))) return;
    if (e.key === 'Escape' && calendarStore.peek) {
      calendarStore.closePeek();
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
  {#if !calendarStore.sidebarCollapsed}
    <aside class="cal-sidebar">
      <CalendarSidebar />
    </aside>
  {/if}
  <section class="cal-main">
    <CalendarHeader />
    {#if calendarStore.view === 'month'}
      <MonthView />
    {:else}
      <TimeGrid />
    {/if}
  </section>
</div>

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
  }

  .calendar-page.no-sidebar {
    grid-template-columns: minmax(0, 1fr);
  }

  .cal-sidebar {
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border-subtle);
  }

  .cal-main {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
</style>
