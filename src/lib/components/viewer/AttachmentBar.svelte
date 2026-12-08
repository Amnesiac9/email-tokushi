<script lang="ts">
  import Icon from '$lib/components/ui/Icon.svelte';
  import type { IconName } from '$lib/components/ui/icons';
  import { api, errorMessage, type MessageAttachment } from '$lib/api';
  import { importStore, isCalendarFile } from '$lib/stores/importEvents.svelte';

  let { messageId, accountId, files, blocked = false }: {
    messageId: number;
    /** The account the email came to (calendar files go into its calendar first). */
    accountId: string;
    files:     MessageAttachment[];
    /** Settings → Reading → Block attachments: names only, nothing opens. */
    blocked?:  boolean;
  } = $props();

  /** Attachment ids being downloaded. */
  let busy = $state<Record<string, boolean>>({});
  let error = $state<string | null>(null);
  /** Last save, offered with "Show in folder". */
  let saved = $state<{ label: string; path: string } | null>(null);

  function formatSize(bytes: number): string {
    if (bytes <= 0) return '';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function iconFor(f: MessageAttachment): IconName {
    if (f.content_type.startsWith('image/')) return 'image';
    if (isCalendarFile(f)) return 'calendar';
    if (f.content_type === 'message/rfc822') return 'mail';
    return 'file';
  }

  const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

  async function run(f: MessageAttachment, verb: string, work: () => Promise<void>) {
    if (busy[f.id]) return;
    busy[f.id] = true;
    error = null;
    try {
      await work();
    } catch (e) {
      error = `Couldn't ${verb} ${f.name}: ${errorMessage(e)}`;
    } finally {
      delete busy[f.id];
    }
  }

  function open(f: MessageAttachment) {
    run(f, 'open', async () => { await api.openAttachment(messageId, f.id); });
  }

  function save(f: MessageAttachment) {
    run(f, 'save', async () => {
      const path = await api.saveAttachment(messageId, f.id);
      saved = { label: `Saved ${fileName(path)} to Downloads.`, path };
    });
  }

  async function saveAll() {
    let count = 0;
    let last = '';
    for (const f of files) {
      await run(f, 'save', async () => {
        last = await api.saveAttachment(messageId, f.id);
        count++;
      });
    }
    if (count > 0) saved = { label: `Saved ${count} file${count === 1 ? '' : 's'} to Downloads.`, path: last };
  }

  function reveal(path: string) {
    api.showInFolder(path).catch(e => { error = errorMessage(e); });
  }
</script>

<div class="attachments" aria-label="Attachments">
  {#if blocked}
    <div class="att-list">
      <span class="att-blocked-label" title="Turn off Block attachments in Settings → Reading to open them">
        <Icon name="lock" size={13} />
        {files.length === 1 ? 'Attachment blocked' : `${files.length} attachments blocked`}
      </span>
      {#each files as f (f.id)}
        <span class="att-chip att-blocked">
          <span class="att-open">
            <Icon name={iconFor(f)} size={14} />
            <span class="att-name">{f.name}</span>
            {#if formatSize(f.size)}<span class="att-size">{formatSize(f.size)}</span>{/if}
          </span>
        </span>
      {/each}
    </div>
    <div class="att-notice">To open them, turn off Block attachments in Settings → Reading.</div>
  {:else}
  <div class="att-list">
    {#each files as f (f.id)}
      <div class="att-chip" class:busy={busy[f.id]}>
        <button class="att-open" onclick={() => open(f)} title="Open {f.name}" disabled={busy[f.id]}>
          {#if busy[f.id]}
            <svg class="spin" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <path d="M21 12a9 9 0 1 1-6.219-8.56"/>
            </svg>
          {:else}
            <Icon name={iconFor(f)} size={14} />
          {/if}
          <span class="att-name">{f.name}</span>
          {#if formatSize(f.size)}<span class="att-size">{formatSize(f.size)}</span>{/if}
        </button>
        {#if isCalendarFile(f)}
          <button
            class="att-save"
            onclick={() => importStore.fromAttachment(messageId, f, accountId)}
            title="Add its events to a calendar"
            aria-label="Add the events in {f.name} to a calendar"
          >
            <Icon name="calendar" size={13} />
          </button>
        {/if}
        <button class="att-save" onclick={() => save(f)} title="Save to Downloads" aria-label="Save {f.name}" disabled={busy[f.id]}>
          <Icon name="download" size={13} />
        </button>
      </div>
    {/each}
    {#if files.length > 1}
      <button class="att-save-all" onclick={saveAll} title="Save every file to Downloads">
        <Icon name="download" size={12} /> Save all
      </button>
    {/if}
  </div>
  {/if}
  {#if !blocked && error}
    <div class="att-notice att-error">{error}</div>
  {:else if !blocked && saved}
    {@const s = saved}
    <div class="att-notice">
      <span>{s.label}</span>
      <button class="att-link" onclick={() => reveal(s.path)}>Show in folder</button>
    </div>
  {/if}
</div>

<style>
  .attachments {
    flex-shrink: 0;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .att-list {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    max-height: 96px;
    overflow-y: auto;
  }

  .att-chip {
    display: inline-flex;
    align-items: stretch;
    max-width: 280px;
    border: 1px solid var(--border-subtle);
    border-radius: 5px;
    background: var(--bg-overlay);
    overflow: hidden;
    transition: border-color 80ms;
  }

  .att-chip:hover { border-color: var(--border-muted); }
  .att-chip.att-blocked { opacity: 0.7; }
  .att-chip.att-blocked:hover { border-color: var(--border-subtle); }
  .att-blocked .att-open { cursor: default; }
  .att-blocked .att-open:hover { background: none; color: var(--text-secondary); }

  .att-blocked-label {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding-right: 2px;
    color: var(--color-warning);
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
  }
  .att-chip.busy { opacity: 0.75; }

  .att-open,
  .att-save {
    display: inline-flex;
    align-items: center;
    border: none;
    background: none;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .att-open {
    gap: 6px;
    min-width: 0;
    padding: 4px 8px;
  }

  .att-open:hover,
  .att-save:hover {
    background: var(--accent-dim);
    color: var(--text-primary);
  }

  .att-open:disabled,
  .att-save:disabled { cursor: progress; }

  .att-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-primary);
  }

  .att-size {
    flex-shrink: 0;
    color: var(--text-tertiary);
  }

  .att-save {
    padding: 0 7px;
    border-left: 1px solid var(--border-subtle);
  }

  .att-save-all {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 8px;
    border: none;
    border-radius: 5px;
    background: none;
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .att-save-all:hover { color: var(--text-primary); background: var(--bg-overlay); }

  .att-notice {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 5px;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .att-error { color: var(--color-error); }

  .att-link {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }

  .att-link:hover { text-decoration: underline; }

  .spin { animation: spin 0.8s linear infinite; flex-shrink: 0; }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
