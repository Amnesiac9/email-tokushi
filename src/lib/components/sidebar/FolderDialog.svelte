<script lang="ts">
  import { untrack } from 'svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import { folderIcon } from '$lib/components/ui/icons';
  import { folderDialog } from '$lib/stores/folderDialog.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { errorMessage, type Folder } from '$lib/api';
  import {
    createFolder, deleteEffect, deleteFolder, isGmailSystem, isWithin, leafName, moveFolder, parentPath, renameFolder,
  } from '$lib/folderActions';

  /** `target` value for the top level (folder ids are never empty). */
  const TOP = '';

  let name   = $state('');
  let target = $state<string | null>(null);
  let busy   = $state(false);
  let error  = $state<string | null>(null);

  const p       = $derived(folderDialog.pending);
  const account = $derived(p ? accountStore.accounts.find(a => a.id === p.accountId) : undefined);
  const folders = $derived(p ? folderStore.getFolders(p.accountId) : []);

  // Fresh fields for each dialog.
  $effect(() => {
    const pending = folderDialog.pending;
    untrack(() => {
      name   = pending?.kind === 'rename' && pending.folder ? leafName(pending.folder) : '';
      target = null;
      busy   = false;
      error  = null;
    });
  });

  const segments = (f: Folder) => f.name.split(f.delimiter ?? '/');

  /** Tree order: parents before their subfolders. */
  function byPath(a: Folder, b: Folder): number {
    const x = segments(a), y = segments(b);
    for (let i = 0; i < Math.min(x.length, y.length); i++) {
      const c = x[i].localeCompare(y[i]);
      if (c !== 0) return c;
    }
    return x.length - y.length;
  }

  /** Where the folder can move: anywhere but into itself or Gmail's own labels. */
  const targets = $derived.by(() => {
    const f = p?.kind === 'move' ? p.folder : null;
    if (!f) return [];
    return folders.filter(t => t.id !== f.id && !isWithin(t, f) && !isGmailSystem(t)).sort(byPath);
  });

  /** The folder is there already. */
  function isCurrent(t: Folder | null): boolean {
    const parent = p?.folder ? parentPath(p.folder) : null;
    return t ? t.name === parent : parent === null;
  }

  const deletion = $derived(p?.kind === 'delete' && p.folder && account ? deleteEffect(account, p.folder, folders) : null);

  const title = $derived.by(() => {
    if (!p) return '';
    const f = p.folder;
    switch (p.kind) {
      case 'create': return f ? `New folder in ${leafName(f)}` : 'New folder';
      case 'rename': return 'Rename folder';
      case 'move':   return f ? `Move “${leafName(f)}”` : 'Move folder';
      case 'delete': return 'Delete folder?';
    }
  });

  const action = $derived(
    p?.kind === 'create' ? ['Create', 'Creating…']
    : p?.kind === 'rename' ? ['Rename', 'Renaming…']
    : p?.kind === 'move' ? ['Move', 'Moving…']
    : ['Delete', 'Deleting…'],
  );

  const ready = $derived.by(() => {
    if (!p) return false;
    switch (p.kind) {
      case 'create': return name.trim() !== '';
      case 'rename': return name.trim() !== '' && (!p.folder || name.trim() !== leafName(p.folder));
      case 'move':   return target !== null;
      case 'delete': return true;
    }
  });

  async function submit() {
    const pending = p;
    if (!pending || busy || !ready) return;
    busy  = true;
    error = null;
    try {
      const { accountId, folder } = pending;
      switch (pending.kind) {
        case 'create':
          await createFolder(accountId, folder, name);
          break;
        case 'rename':
          await renameFolder(accountId, folder!, name);
          break;
        case 'move':
          await moveFolder(accountId, folder!, target === TOP ? null : (folders.find(f => f.id === target) ?? null));
          break;
        case 'delete':
          await deleteFolder(accountId, folder!);
          break;
      }
      if (folderDialog.pending === pending) folderDialog.close();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  function close() {
    if (!busy) folderDialog.close();
  }

  function autofocus(node: HTMLInputElement) {
    // After the dialog focuses itself.
    requestAnimationFrame(() => {
      node.focus();
      node.select();
    });
  }
</script>

{#if p}
  <Modal open={true} {title} onclose={close}>
    {#snippet body()}
      {#if p.kind === 'create' || p.kind === 'rename'}
        <form onsubmit={(e) => { e.preventDefault(); submit(); }}>
          <label class="fd-field">
            <span>Name</span>
            <input class="fd-input" bind:value={name} use:autofocus maxlength="200" spellcheck="false" disabled={busy} />
          </label>
        </form>
        {#if p.kind === 'create'}
          <p class="fd-note">{p.folder ? `Inside ${p.folder.name}` : `At the top level of ${account ? accountStore.name(account) : 'the account'}`}</p>
        {/if}
      {:else if p.kind === 'move'}
        <div class="fd-targets" role="listbox" aria-label="Move to">
          {#each [null, ...targets] as t (t?.id ?? TOP)}
            {@const value = t?.id ?? TOP}
            {@const current = isCurrent(t)}
            <button
              type="button"
              role="option"
              class="fd-target"
              class:fd-selected={target === value}
              aria-selected={target === value}
              disabled={current || busy}
              style:padding-left="{8 + (t ? segments(t).length - 1 : 0) * 14}px"
              onclick={() => (target = value)}
              ondblclick={() => { target = value; submit(); }}
            >
              <Icon name={t ? folderIcon(t.special_use, leafName(t)) : 'inboxes'} size={14} />
              <span class="fd-target-name">{t ? leafName(t) : 'Top level'}</span>
              {#if current}<span class="fd-current">Current</span>{/if}
            </button>
          {/each}
        </div>
      {:else if deletion}
        <p class="fd-text" class:fd-warn={deletion.forGood}>{deletion.text}</p>
      {/if}
      {#if error}
        <p class="fd-error">{error}</p>
      {/if}
    {/snippet}
    {#snippet footer()}
      <button class="modal-btn modal-btn-secondary" onclick={close} disabled={busy}>Cancel</button>
      <button
        class="modal-btn {p.kind === 'delete' ? 'modal-btn-danger' : 'modal-btn-primary'}"
        onclick={submit}
        disabled={busy || !ready}
      >{busy ? action[1] : action[0]}</button>
    {/snippet}
  </Modal>
{/if}

<style>
  .fd-field { display: flex; flex-direction: column; gap: 4px; }
  .fd-field > span { font-size: var(--text-xs); color: var(--text-secondary); }

  .fd-input {
    background: var(--bg-inset);
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    padding: 6px 9px;
    min-width: 0;
  }
  .fd-input:focus { outline: none; border-color: var(--accent-border); }

  .fd-note {
    margin: 8px 0 0;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    word-break: break-word;
  }

  .fd-targets {
    display: flex;
    flex-direction: column;
    max-height: 320px;
    overflow-y: auto;
    padding: 4px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-inset);
  }

  .fd-target {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 5px 8px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }
  .fd-target:hover:not(:disabled) { background: var(--bg-overlay); color: var(--text-primary); }
  .fd-target.fd-selected { background: var(--accent-dim); color: var(--accent); }
  .fd-target:disabled { cursor: default; opacity: 0.55; }
  .fd-target-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .fd-current { font-size: var(--text-xs); color: var(--text-tertiary); }

  .fd-text { margin: 0; color: var(--text-secondary); }
  .fd-warn {
    padding: 6px 8px;
    border-left: 3px solid var(--color-error);
    border-radius: 2px;
    background: color-mix(in srgb, var(--color-error) 10%, transparent);
    color: var(--text-primary);
  }

  .fd-error {
    margin: 10px 0 0;
    color: var(--color-error);
    font-size: var(--text-xs);
    white-space: pre-line;
    word-break: break-word;
  }
</style>
