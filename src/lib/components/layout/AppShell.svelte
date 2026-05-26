<script lang="ts">
  import PaneResizer from './PaneResizer.svelte';
  import AccountSidebar from '../sidebar/AccountSidebar.svelte';
  import MessageList from '../message-list/MessageList.svelte';
  import MessageViewer from '../viewer/MessageViewer.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { onMount } from 'svelte';

  onMount(() => {
    accountStore.load();
  });
</script>

<div
  class="app-shell"
  style:--sidebar-w="{uiStore.sidebarCollapsed ? 0 : uiStore.sidebarWidth}px"
  style:--list-w="{uiStore.listCollapsed ? 0 : uiStore.listWidth}px"
>
  <aside class="pane pane-sidebar" class:collapsed={uiStore.sidebarCollapsed}>
    <AccountSidebar />
  </aside>

  <PaneResizer onDrag={(d) => uiStore.resizeSidebar(d)} />

  <section class="pane pane-list" class:collapsed={uiStore.listCollapsed}>
    <MessageList />
  </section>

  <PaneResizer onDrag={(d) => uiStore.resizeList(d)} />

  <main class="pane pane-viewer">
    <MessageViewer />
  </main>
</div>
