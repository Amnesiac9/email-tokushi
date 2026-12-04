<script lang="ts">
  // Insert or edit a link (Ctrl+K), as the new Outlook asks: the text to
  // show, filled with the selected text, and the address.
  import Modal from '$lib/components/ui/Modal.svelte';

  let {
    text: initialText = '',
    href: initialHref = '',
    editing = false,
    onsave,
    onremove,
    onclose,
  }: {
    /** Display text to start with (the selection, or the link's own text). */
    text?:    string;
    href?:    string;
    /** Editing an existing link (offers Remove link). */
    editing?: boolean;
    onsave:   (text: string, href: string) => void;
    onremove?: () => void;
    onclose:  () => void;
  } = $props();

  // svelte-ignore state_referenced_locally (starting values; the fields own them from here)
  let text = $state(initialText);
  // svelte-ignore state_referenced_locally
  let href = $state(initialHref);

  /**
   * What the address means: as typed when it has a scheme, `mailto:` for an
   * email address, else a web address (`example.com` → `https://example.com`).
   */
  function normalize(raw: string): string {
    const v = raw.trim();
    if (!v) return '';
    if (/^[a-z][a-z0-9+.-]*:/i.test(v)) return v;
    if (/^[^\s@/]+@[^\s@/]+\.[^\s@/]+$/.test(v)) return `mailto:${v}`;
    return `https://${v.replace(/^\/+/, '')}`;
  }

  const address = $derived(normalize(href));
  /** Only web, email and phone links (no `javascript:` and the like). */
  const valid = $derived(/^(https?:\/\/[^\s]+|mailto:[^\s]+|tel:[+\d][\d\s().-]*)$/i.test(address));

  function save() {
    if (!valid) return;
    onsave(text.trim() ? text : address.replace(/^mailto:/i, ''), address);
  }
</script>

<Modal open title={editing ? 'Edit link' : 'Insert link'} {onclose}>
  {#snippet body()}
    <form class="ld-form" onsubmit={(e) => { e.preventDefault(); save(); }}>
      <label class="ld-label" for="link-text">Display text</label>
      <input
        id="link-text"
        class="ld-input"
        bind:value={text}
        placeholder="Text to show (the address if left empty)"
        autocomplete="off"
      />
      <label class="ld-label" for="link-address">Address</label>
      <!-- svelte-ignore a11y_autofocus -->
      <input
        id="link-address"
        class="ld-input"
        bind:value={href}
        placeholder="https://example.com or name@example.com"
        autocomplete="off"
        spellcheck="false"
        autofocus
      />
      {#if href.trim() && !valid}
        <p class="ld-hint error">Use a web address, an email address or a phone number (tel:).</p>
      {:else if address && address !== href.trim()}
        <p class="ld-hint">Links to {address}</p>
      {/if}
      <!-- Enter in either field saves. -->
      <button type="submit" hidden aria-hidden="true" tabindex="-1"></button>
    </form>
  {/snippet}
  {#snippet footer()}
    {#if editing && onremove}
      <button type="button" class="modal-btn modal-btn-secondary ld-remove" onclick={onremove}>Remove link</button>
    {/if}
    <button type="button" class="modal-btn modal-btn-secondary" onclick={onclose}>Cancel</button>
    <button type="button" class="modal-btn modal-btn-primary" disabled={!valid} onclick={save}>
      {editing ? 'Save' : 'Insert'}
    </button>
  {/snippet}
</Modal>

<style>
  .ld-form {
    display: flex;
    flex-direction: column;
  }

  .ld-label {
    margin-bottom: 5px;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .ld-label:not(:first-child) { margin-top: 12px; }

  .ld-input {
    height: 32px;
    padding: 0 10px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    user-select: text;
  }

  .ld-input:focus {
    outline: none;
    border-color: var(--accent-border);
    box-shadow: 0 0 0 2px var(--accent-dim);
  }

  .ld-hint {
    margin: 6px 0 0;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    overflow-wrap: anywhere;
  }

  .ld-hint.error { color: var(--color-error); }

  .ld-remove { margin-right: auto; }
</style>
