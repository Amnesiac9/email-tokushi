<script lang="ts">
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { VIEWER_ACTIONS, type ViewerActionId } from '$lib/viewerActions';
  import Icon from '$lib/components/ui/Icon.svelte';

  // ── Message toolbar: shown actions in order; the rest are under "More" ────
  const shownActions = $derived(settingsStore.general.viewerActions);
  const toolbarRows = $derived([
    ...shownActions.map(id => VIEWER_ACTIONS.find(a => a.id === id)!).filter(Boolean),
    ...VIEWER_ACTIONS.filter(a => !shownActions.includes(a.id)),
  ]);

  function setShown(id: ViewerActionId, shown: boolean) {
    const list = shownActions.filter(a => a !== id);
    settingsStore.setGeneral({ viewerActions: shown ? [...list, id] : list });
  }

  function moveAction(id: ViewerActionId, by: -1 | 1) {
    const list = [...shownActions];
    const i = list.indexOf(id);
    const j = i + by;
    if (i === -1 || j < 0 || j >= list.length) return;
    [list[i], list[j]] = [list[j], list[i]];
    settingsStore.setGeneral({ viewerActions: list });
  }

  const markReadOptions = [
    { value:  0, label: 'Instantly' },
    { value:  2, label: 'After 2 seconds' },
    { value:  5, label: 'After 5 seconds' },
    { value: -1, label: 'Never' },
  ];

  const previewOptions = [
    { value: 1, label: '1 line' },
    { value: 2, label: '2 lines' },
    { value: 3, label: '3 lines' },
  ];
</script>

<div class="panel">
  <h2 class="panel-title">Reading</h2>

  <section class="setting-group">
    <h3 class="group-title">Mark as read</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Mark messages as read automatically</span>
        <span class="setting-desc">When you open a message, mark it as read after a delay.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.markReadAfter}
          onchange={(e) => settingsStore.setGeneral({ markReadAfter: Number((e.target as HTMLSelectElement).value) })}
        >
          {#each markReadOptions as opt}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Privacy and security</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Block attachments</span>
        <span class="setting-desc">Received files can't be opened, saved or forwarded; their names still show. To open one, turn this off and go back to the email.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.blockAttachments}
            onchange={(e) => settingsStore.setGeneral({ blockAttachments: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Images from the internet</span>
        <span class="setting-desc">Loading them tells senders when you opened their email, and from where. Images sent inside the email always show.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.remoteImages}
          onchange={(e) => settingsStore.setGeneral({ remoteImages: (e.target as HTMLSelectElement).value as 'ask' | 'always' })}
        >
          <option value="ask">Ask first</option>
          <option value="always">Always load</option>
        </select>
      </div>
    </div>
    {#if settingsStore.general.remoteImages === 'ask'}
      <div class="setting-row senders-row">
        <div class="setting-info">
          <span class="setting-label">Always load from</span>
          {#if settingsStore.general.imageSenders.length === 0}
            <span class="setting-desc">No senders yet. Choose “Always from sender” on an email to add one.</span>
          {:else}
            <div class="sender-chips">
              {#each settingsStore.general.imageSenders as sender (sender)}
                <span class="sender-chip">
                  {sender}
                  <button
                    aria-label="Stop loading images from {sender}"
                    title="Remove"
                    onclick={() => settingsStore.setGeneral({ imageSenders: settingsStore.general.imageSenders.filter(s => s !== sender) })}
                  ><Icon name="close" size={10} strokeWidth={2.5} /></button>
                </span>
              {/each}
            </div>
          {/if}
        </div>
      </div>
    {/if}
  </section>

  <section class="setting-group">
    <h3 class="group-title">Message toolbar</h3>
    <p class="group-desc">Actions shown above an open message, in order. The rest are under “More”.</p>
    {#each toolbarRows as action (action.id)}
      {@const shown = shownActions.includes(action.id)}
      {@const at = shownActions.indexOf(action.id)}
      <div class="setting-row action-row">
        <div class="setting-info action-info">
          <Icon name={action.icon} size={14} />
          <span class="setting-label">{action.label}</span>
        </div>
        <div class="setting-control action-controls">
          {#if shown}
            <button class="order-btn" title="Move left" aria-label="Move {action.label} earlier" disabled={at === 0}
              onclick={() => moveAction(action.id, -1)}><Icon name="arrowUp" size={11} /></button>
            <button class="order-btn" title="Move right" aria-label="Move {action.label} later" disabled={at === shownActions.length - 1}
              onclick={() => moveAction(action.id, 1)}><Icon name="arrowDown" size={11} /></button>
          {/if}
          <label class="settings-toggle" title={shown ? 'On the toolbar' : 'Under “More”'}>
            <input
              type="checkbox"
              checked={shown}
              onchange={(e) => setShown(action.id, (e.target as HTMLInputElement).checked)}
            />
            <span class="settings-toggle-track"></span>
          </label>
        </div>
      </div>
    {/each}
  </section>

  <section class="setting-group">
    <h3 class="group-title">Message list</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Preview lines</span>
        <span class="setting-desc">Number of preview lines shown per message in the list.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.previewLines}
          onchange={(e) => settingsStore.setGeneral({ previewLines: Number((e.target as HTMLSelectElement).value) })}
        >
          {#each previewOptions as opt}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Group by conversation</span>
        <span class="setting-desc">Show each conversation as one row, with your replies from Sent inside it.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.conversationView}
            onchange={(e) => settingsStore.setGeneral({ conversationView: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Compact list</span>
        <span class="setting-desc">Reduce padding between message rows.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.compactList}
            onchange={(e) => settingsStore.setGeneral({ compactList: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Date format</span>
        <span class="setting-desc">How message timestamps are displayed.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.dateFormat}
          onchange={(e) => settingsStore.setGeneral({ dateFormat: (e.target as HTMLSelectElement).value as 'relative' | 'absolute' })}
        >
          <option value="relative">Relative (3:42 PM, Thu 3:42 PM, May 28)</option>
          <option value="absolute">Absolute (May 31)</option>
        </select>
      </div>
    </div>
  </section>
</div>

<style>
  @import '../settings-shared.css';

  .sender-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 6px;
  }

  .sender-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 4px 2px 8px;
    border: 1px solid var(--border-muted);
    border-radius: 12px;
    background: var(--bg-overlay);
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .sender-chip button {
    display: flex;
    padding: 2px;
    border: none;
    border-radius: 50%;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  .sender-chip button:hover { color: var(--color-error); }

  .group-desc {
    margin: -4px 0 6px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .action-info {
    flex-direction: row !important;
    align-items: center;
    gap: 8px;
  }

  .action-controls {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .order-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .order-btn:disabled { opacity: 0.35; cursor: default; }
  .order-btn:hover:not(:disabled) { background: var(--bg-overlay); color: var(--text-primary); }

</style>
