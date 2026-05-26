class UIStore {
  sidebarWidth = $state(220);
  listWidth = $state(320);
  sidebarCollapsed = $state(false);
  listCollapsed = $state(false);

  resizeSidebar(delta: number) {
    this.sidebarWidth = Math.max(180, Math.min(300, this.sidebarWidth + delta));
  }

  resizeList(delta: number) {
    this.listWidth = Math.max(260, Math.min(480, this.listWidth + delta));
  }

  toggleSidebar() {
    this.sidebarCollapsed = !this.sidebarCollapsed;
  }

  toggleList() {
    this.listCollapsed = !this.listCollapsed;
  }
}

export const uiStore = new UIStore();
