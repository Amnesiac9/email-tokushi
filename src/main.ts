import './app.css';
import App from './App.svelte';
import { mount } from 'svelte';
import { loadPersistedState } from '$lib/stores/persist';
import { settingsStore } from '$lib/stores/settings.svelte';
import { folderStore } from '$lib/stores/folders.svelte';
import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';

// Load persisted preferences before the UI renders so stores start with the
// user's saved state rather than defaults.
const app = loadPersistedState().then(() => {
  settingsStore.hydrate();
  folderStore.hydrate();
  messageFlagsStore.hydrate();
  return mount(App, { target: document.getElementById('app')! });
});

export default app;
