<script lang="ts">
  import { onMount } from 'svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { api, errorMessage, type DownloadedLanguage } from '$lib/api';
  import { languageName, systemLanguage, targetLanguages } from '$lib/translate/languages';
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

  // Dragging a row onto a shown action puts it there (showing it if it was
  // under "More"); onto a hidden one, moves it under "More".
  // Pointer events rather than HTML drag and drop: a native drag shows the
  // whole row as its image and can leave the window (WebKitGTK hands it to
  // the desktop).
  let dragging = $state<ViewerActionId | null>(null);
  let drop = $state<{ id: ViewerActionId; pos: 'before' | 'after' } | null>(null);
  let ghost = $state<{ x: number; y: number } | null>(null);
  let press: { id: ViewerActionId; x: number; y: number; pointer: number } | null = null;

  function pointerDown(e: PointerEvent, id: ViewerActionId) {
    if (e.button !== 0 || (e.target as HTMLElement).closest('button, label, input')) return;
    e.preventDefault();
    press = { id, x: e.clientX, y: e.clientY, pointer: e.pointerId };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function pointerMove(e: PointerEvent) {
    if (!press || e.pointerId !== press.pointer) return;
    if (!dragging) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < 4) return;
      dragging = press.id;
    }
    ghost = { x: e.clientX, y: e.clientY };
    const rows = [...document.querySelectorAll<HTMLElement>('.action-row[data-action]')];
    const row = rows.find(r => { const b = r.getBoundingClientRect(); return e.clientY >= b.top && e.clientY < b.bottom; });
    if (!row) { drop = null; return; }
    const rect = row.getBoundingClientRect();
    drop = { id: row.dataset.action as ViewerActionId, pos: e.clientY < rect.top + rect.height / 2 ? 'before' : 'after' };
  }

  function pointerUp(e: PointerEvent) {
    if (!press || e.pointerId !== press.pointer) return;
    const from = dragging;
    if (from && drop && drop.id !== from) {
      const list = shownActions.filter(a => a !== from);
      const at = list.indexOf(drop.id);
      if (at === -1) setShown(from, false);
      else {
        list.splice(drop.pos === 'before' ? at : at + 1, 0, from);
        settingsStore.setGeneral({ viewerActions: list });
      }
    }
    dragEnd();
  }

  function dragEnd() {
    press = null;
    dragging = null;
    drop = null;
    ghost = null;
  }

  const draggedAction = $derived(dragging ? VIEWER_ACTIONS.find(a => a.id === dragging) : undefined);

  // ── Senders whose remote images always load ──────────────────────────────
  let senderFilter = $state('');
  const senders = $derived.by(() => {
    const q = senderFilter.trim().toLowerCase();
    return settingsStore.general.imageSenders
      .filter(s => s.includes(q))
      .sort((a, b) => a.localeCompare(b));
  });

  // ── Translation: downloaded models ──────────────────────────────────────
  let downloaded = $state<DownloadedLanguage[] | null>(null);
  let downloadError = $state<string | null>(null);

  async function loadDownloaded() {
    try {
      downloaded = await api.listTranslationLanguages();
      downloadError = null;
    } catch (e) {
      downloadError = errorMessage(e);
    }
  }

  async function deleteDownloaded(language: string | null) {
    try {
      await api.deleteTranslationLanguage(language);
    } catch (e) {
      downloadError = errorMessage(e);
    }
    await loadDownloaded();
  }

  onMount(loadDownloaded);

  const mb = (bytes: number) => `${Math.max(1, Math.round(bytes / 1_000_000))} MB`;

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
          <span class="setting-label">Always load images from these senders</span>
          {#if settingsStore.general.imageSenders.length === 0}
            <span class="setting-desc">No senders yet. Choose “Always from sender” on an email to add one.</span>
          {:else}
            <input
              class="sender-filter"
              type="search"
              placeholder={settingsStore.general.imageSenders.length === 1 ? 'Search 1 sender' : `Search ${settingsStore.general.imageSenders.length} senders`}
              aria-label="Search senders"
              spellcheck="false"
              bind:value={senderFilter}
            />
            <div class="sender-chips">
              {#each senders as sender (sender)}
                <span class="sender-chip">
                  {sender}
                  <button
                    aria-label="Stop loading images from {sender}"
                    title="Remove"
                    onclick={() => settingsStore.setGeneral({ imageSenders: settingsStore.general.imageSenders.filter(s => s !== sender) })}
                  ><Icon name="close" size={10} strokeWidth={2.5} /></button>
                </span>
              {:else}
                <span class="setting-desc">No senders match.</span>
              {/each}
            </div>
          {/if}
        </div>
      </div>
    {/if}
  </section>

  <section class="setting-group">
    <h3 class="group-title">Meetings</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Suggest meetings</span>
        <span class="setting-desc">When an email suggests a time, such as “How about 1pm today?”, a bar above it offers to schedule it. For emails in English, read on this computer.</span>
      </div>
      <div class="setting-control">
        <label class="settings-toggle">
          <input
            type="checkbox"
            checked={settingsStore.general.suggestMeetings}
            onchange={(e) => settingsStore.setGeneral({ suggestMeetings: (e.target as HTMLInputElement).checked })}
          />
          <span class="settings-toggle-track"></span>
        </label>
      </div>
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Translation</h3>
    <p class="group-desc">Messages are translated on this computer with Firefox's translation models, so their text never leaves it. Each language's model (about 20–50 MB) is downloaded from Mozilla the first time it's needed.</p>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Messages in other languages</span>
        <span class="setting-desc">A bar above the message offers to translate it, or it's translated as it opens.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.translateMode}
          onchange={(e) => settingsStore.setGeneral({ translateMode: (e.target as HTMLSelectElement).value as 'ask' | 'always' | 'off' })}
        >
          <option value="ask">Offer to translate</option>
          <option value="always">Translate automatically</option>
          <option value="off">Don't translate</option>
        </select>
      </div>
    </div>
    {#if settingsStore.general.translateMode !== 'off'}
      <div class="setting-row">
        <div class="setting-info">
          <span class="setting-label">Translate into</span>
        </div>
        <div class="setting-control">
          <select
            class="select-input"
            value={settingsStore.general.translateTo}
            onchange={(e) => settingsStore.setGeneral({ translateTo: (e.target as HTMLSelectElement).value })}
          >
            <option value="">{languageName(systemLanguage())} (system language)</option>
            {#each targetLanguages() as code (code)}
              <option value={code}>{languageName(code)}</option>
            {/each}
          </select>
        </div>
      </div>
      <div class="setting-row senders-row">
        <div class="setting-info">
          <span class="setting-label">Never translate</span>
          {#if settingsStore.general.neverTranslate.length === 0}
            <span class="setting-desc">No languages yet. Choose “Never translate” on a message to add its language.</span>
          {:else}
            <div class="sender-chips">
              {#each settingsStore.general.neverTranslate as code (code)}
                <span class="sender-chip">
                  {languageName(code)}
                  <button
                    aria-label="Offer to translate {languageName(code)} again"
                    title="Remove"
                    onclick={() => settingsStore.setGeneral({ neverTranslate: settingsStore.general.neverTranslate.filter(c => c !== code) })}
                  ><Icon name="close" size={10} strokeWidth={2.5} /></button>
                </span>
              {/each}
            </div>
          {/if}
        </div>
      </div>
    {/if}
    <div class="setting-row senders-row">
      <div class="setting-info">
        <span class="setting-label">Downloaded languages</span>
        {#if downloadError}
          <span class="setting-desc error-text">{downloadError}</span>
        {:else if downloaded && downloaded.length === 0}
          <span class="setting-desc">None yet.</span>
        {:else if downloaded}
          <div class="sender-chips">
            {#each downloaded as lang (lang.language)}
              <span class="sender-chip">
                {languageName(lang.language)} · {mb(lang.bytes)}
                <button
                  aria-label="Delete the {languageName(lang.language)} model"
                  title="Delete (downloaded again when needed)"
                  onclick={() => deleteDownloaded(lang.language)}
                ><Icon name="close" size={10} strokeWidth={2.5} /></button>
              </span>
            {/each}
          </div>
        {/if}
      </div>
      {#if downloaded && downloaded.length > 0}
        <div class="setting-control">
          <button class="action-btn" onclick={() => deleteDownloaded(null)}>Delete all</button>
        </div>
      {/if}
    </div>
  </section>

  <section class="setting-group">
    <h3 class="group-title">Message toolbar</h3>
    <p class="group-desc">Actions shown above an open message, in order; drag to reorder. The rest are under “More”.</p>
    {#each toolbarRows as action (action.id)}
      {@const shown = shownActions.includes(action.id)}
      {@const at = shownActions.indexOf(action.id)}
      <div
        class="setting-row action-row"
        class:dragging={dragging === action.id}
        class:drop-before={drop?.id === action.id && drop.pos === 'before'}
        class:drop-after={drop?.id === action.id && drop.pos === 'after'}
        data-action={action.id}
        role="listitem"
        title="Drag to reorder"
        onpointerdown={(e) => pointerDown(e, action.id)}
        onpointermove={pointerMove}
        onpointerup={pointerUp}
        onpointercancel={dragEnd}
        onlostpointercapture={dragEnd}
      >
        <div class="setting-info action-info">
          <span class="grip"><Icon name="grip" size={12} /></span>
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
    {#if draggedAction && ghost}
      <div class="drag-ghost" style:left="{ghost.x}px" style:top="{ghost.y}px">
        <Icon name={draggedAction.icon} size={13} />{draggedAction.label}
      </div>
    {/if}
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
        <span class="setting-label">Tags in the list</span>
        <span class="setting-desc">A tag icon in the row's corner, or each tag's name as a coloured chip before the preview.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.general.tagStyle}
          onchange={(e) => settingsStore.setGeneral({ tagStyle: (e.target as HTMLSelectElement).value as 'icon' | 'chips' })}
        >
          <option value="icon">Icon</option>
          <option value="chips">Chips</option>
        </select>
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

  .senders-row .setting-info { flex: 1; min-width: 0; }

  .sender-filter {
    width: 100%;
    max-width: 320px;
    margin-top: 6px;
    padding: 4px 10px;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    background: var(--bg-overlay);
    color: var(--text-primary);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
  }
  .sender-filter:focus { outline: none; border-color: var(--accent-border); }

  /* About four rows of chips, then the list scrolls. */
  .sender-chips {
    display: flex;
    flex-wrap: wrap;
    align-content: flex-start;
    gap: 6px;
    max-height: 112px;
    margin-top: 8px;
    overflow-y: auto;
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

  .error-text { color: var(--color-error); }

  .action-btn {
    padding: 4px 12px;
    border-radius: 5px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    cursor: pointer;
    white-space: nowrap;
  }

  .action-btn:hover { background: var(--bg-elevated); color: var(--text-primary); border-color: var(--border-subtle); }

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

  .action-row { cursor: grab; user-select: none; -webkit-user-select: none; touch-action: none; }
  .action-row.dragging { cursor: grabbing; }

  .drag-ghost {
    position: fixed;
    z-index: 1000;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-overlay);
    box-shadow: 0 4px 12px rgb(0 0 0 / 0.25);
    color: var(--text-primary);
    font-size: var(--text-sm);
    pointer-events: none;
    transform: translate(12px, -50%);
  }
  .action-row.dragging { opacity: 0.4; }
  .action-row.drop-before { box-shadow: inset 0 2px 0 var(--accent); }
  .action-row.drop-after  { box-shadow: inset 0 -2px 0 var(--accent); }
  .grip { display: flex; color: var(--text-tertiary); }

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
