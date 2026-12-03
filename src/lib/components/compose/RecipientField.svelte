<script lang="ts">
  // A To / Cc / Bcc field, Outlook-style: each recipient is a chip (its name,
  // the address on hover) with its own ×, and a box to type more, which
  // suggests people you've exchanged mail with.  A typed address becomes a
  // chip on , ; Enter, Tab or leaving the field.  Backspace in the empty box
  // selects the last chip, again removes it; double-click a chip to edit it.
  import { untrack } from 'svelte';
  import { api, type EventPerson } from '$lib/api';
  import { formatAddress, parseAddresses, type Address } from '$lib/addresses';

  let {
    value,
    accountId,
    label,
    placeholder = '',
    onchange,
    inputEl = $bindable(null),
  }: {
    /** The field as text (`a@b.c, Name <d@e.f>`). */
    value:        string;
    /** Whose mail the suggestions come from. */
    accountId:    string;
    /** For screen readers ("To", "Cc", ...). */
    label:        string;
    placeholder?: string;
    /** The field as text: the chips, then whatever is still being typed. */
    onchange:     (value: string) => void;
    inputEl?:     HTMLInputElement | null;
  } = $props();

  const ADDRESS = /^[^\s@<>,;"]+@[^\s@<>,;"]+\.[^\s@<>,;"]+$/;

  let chips    = $state<Address[]>(untrack(() => parseAddresses(value)));
  let text     = $state('');
  /** A chip picked with the keyboard or a click (Backspace / Delete removes it). */
  let selected = $state<number | null>(null);
  let suggestions = $state<EventPerson[]>([]);
  let active = $state(0);
  let focused = $state(false);

  // Changed from outside (not by typing here): show that.
  let lastEmitted = untrack(() => value);
  $effect(() => {
    const v = value;
    if (v === lastEmitted) return;
    lastEmitted = v;
    untrack(() => {
      chips = parseAddresses(v);
      text = '';
      selected = null;
    });
  });

  function emit() {
    const next = [...chips.map(formatAddress), text.trim()].filter(Boolean).join(', ');
    lastEmitted = next;
    onchange(next);
  }

  const has = (address: string) => chips.some(c => c.address.toLowerCase() === address.toLowerCase());

  /** Typed text (one or several addresses) becomes chips. */
  function commit(raw = text) {
    for (const a of parseAddresses(raw)) {
      if (!has(a.address)) chips.push(a);
    }
    text = '';
    suggestions = [];
    selected = null;
    emit();
  }

  function pick(p: EventPerson) {
    if (!has(p.address)) chips.push({ name: p.name, address: p.address });
    text = '';
    suggestions = [];
    selected = null;
    emit();
  }

  function remove(i: number) {
    chips.splice(i, 1);
    selected = null;
    emit();
    inputEl?.focus();
  }

  /** Back into the box to change it. */
  function edit(i: number) {
    const [chip] = chips.splice(i, 1);
    if (text.trim()) commit();
    text = formatAddress(chip);
    selected = null;
    emit();
    search(text);
    inputEl?.focus();
  }

  let timer: ReturnType<typeof setTimeout> | null = null;
  let asked = 0;
  function search(query: string) {
    if (timer) clearTimeout(timer);
    const q = query.trim();
    if (q.length < 2) {
      suggestions = [];
      return;
    }
    timer = setTimeout(async () => {
      const ticket = ++asked;
      try {
        const found = await api.suggestPeople(accountId, q);
        if (ticket !== asked || !text.trim()) return;
        suggestions = found.filter(p => !has(p.address)).slice(0, 8);
        active = 0;
      } catch (e) {
        console.error('Suggestions failed:', e);
      }
    }, 120);
  }

  function onInput() {
    selected = null;
    emit();
    search(text);
  }

  function onKeydown(e: KeyboardEvent) {
    const empty = text === '';
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp':
        if (!suggestions.length) return;
        e.preventDefault();
        active = (active + (e.key === 'ArrowDown' ? 1 : suggestions.length - 1)) % suggestions.length;
        return;
      case 'Enter':
        // Ctrl+Enter sends: with what's typed, but let it through.
        if (e.ctrlKey || e.metaKey) {
          if (text.trim()) commit();
          return;
        }
        if (suggestions.length) { e.preventDefault(); pick(suggestions[active]); }
        else if (text.trim()) { e.preventDefault(); commit(); }
        return;
      case 'Tab':
        // Taken, then on to the next field.
        if (e.shiftKey) { if (text.trim()) commit(); return; }
        if (suggestions.length && text.trim()) pick(suggestions[active]);
        else if (text.trim()) commit();
        return;
      case ',':
      case ';':
        e.preventDefault();
        if (text.trim()) commit();
        return;
      case 'Escape':
        if (suggestions.length || selected !== null) {
          e.stopPropagation();
          suggestions = [];
          selected = null;
        }
        return;
      case 'Backspace':
        if (selected !== null) { e.preventDefault(); remove(selected); }
        else if (empty && chips.length) { e.preventDefault(); selected = chips.length - 1; }
        return;
      case 'Delete':
        if (selected !== null) { e.preventDefault(); remove(selected); }
        return;
      case 'ArrowLeft':
        if (selected !== null) { e.preventDefault(); selected = Math.max(0, selected - 1); }
        else if (empty && chips.length) { e.preventDefault(); selected = chips.length - 1; }
        return;
      case 'ArrowRight':
        if (selected !== null) {
          e.preventDefault();
          selected = selected + 1 < chips.length ? selected + 1 : null;
        }
        return;
      default:
        if (selected !== null && e.key.length === 1 && !e.ctrlKey && !e.metaKey) selected = null;
    }
  }

  /** Several addresses pasted at once become chips straight away. */
  function onPaste(e: ClipboardEvent) {
    const pasted = e.clipboardData?.getData('text/plain') ?? '';
    if (!/[,;\n]/.test(pasted.trim()) && (pasted.match(/@/g)?.length ?? 0) < 2) return;
    e.preventDefault();
    commit(`${text}${pasted.replace(/\r?\n/g, ',')}`);
  }

  function onBlur() {
    focused = false;
    // After a click on a suggestion has been handled.
    setTimeout(() => {
      if (focused) return;
      if (text.trim()) commit();
      suggestions = [];
      selected = null;
    }, 150);
  }

  function chipTitle(c: Address): string {
    const full = c.name ? `${c.name} <${c.address}>` : c.address;
    return ADDRESS.test(c.address) ? full : `${full}: this doesn't look like an email address`;
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions (focuses the box; keys are handled there) -->
<div class="recipients" class:focused onclick={(e) => { if (e.target === e.currentTarget) inputEl?.focus(); }}>
  {#each chips as chip, i}
    <span
      class="chip"
      class:selected={selected === i}
      class:invalid={!ADDRESS.test(chip.address)}
      title={chipTitle(chip)}
    >
      <button
        type="button"
        class="chip-name"
        tabindex="-1"
        onmousedown={(e) => e.preventDefault()}
        onclick={() => { selected = selected === i ? null : i; inputEl?.focus(); }}
        ondblclick={() => edit(i)}
      >{chip.name || chip.address}</button>
      <button
        type="button"
        class="chip-x"
        tabindex="-1"
        aria-label="Remove {chip.name || chip.address}"
        title="Remove"
        onmousedown={(e) => e.preventDefault()}
        onclick={() => remove(i)}
      >
        <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12"/></svg>
      </button>
    </span>
  {/each}
  <div class="entry">
    <input
      bind:this={inputEl}
      bind:value={text}
      type="text"
      aria-label={label}
      autocomplete="off"
      spellcheck="false"
      placeholder={chips.length ? '' : placeholder}
      oninput={onInput}
      onkeydown={onKeydown}
      onpaste={onPaste}
      onfocus={() => (focused = true)}
      onblur={onBlur}
    />
    {#if suggestions.length && focused}
      <ul class="suggestions" role="listbox" aria-label="Suggestions">
        {#each suggestions as p, i (p.address)}
          <li>
            <button
              type="button"
              role="option"
              tabindex="-1"
              aria-selected={i === active}
              class:active={i === active}
              onmousedown={(e) => { e.preventDefault(); pick(p); }}
            >
              <span class="s-name">{p.name || p.address}</span>
              {#if p.name}<span class="s-address">{p.address}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .recipients {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    cursor: text;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    max-width: 100%;
    min-width: 0;
    border: 1px solid var(--border-muted);
    border-radius: 4px;
    background: var(--bg-overlay);
    font-size: var(--text-sm);
    line-height: 1.4;
    transition: background 80ms, border-color 80ms;
  }

  .chip:hover { border-color: var(--accent-border); }

  .chip.invalid {
    border-color: color-mix(in srgb, var(--color-error) 55%, transparent);
    background: color-mix(in srgb, var(--color-error) 10%, transparent);
  }

  .chip.invalid .chip-name {
    color: var(--color-error);
    text-decoration: underline wavy color-mix(in srgb, var(--color-error) 60%, transparent);
    text-underline-offset: 3px;
  }

  /* Picked (Backspace / Delete removes it): over the invalid look too. */
  .chip.selected {
    background: var(--accent-dim);
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }

  .chip-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 0 2px 0 7px;
    border: none;
    background: none;
    color: var(--text-primary);
    font: inherit;
    cursor: default;
  }

  .chip-x {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 18px;
    height: 18px;
    margin-right: 2px;
    padding: 0;
    border: none;
    border-radius: 3px;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  .chip-x:hover {
    color: var(--color-error);
    background: color-mix(in srgb, var(--color-error) 12%, transparent);
  }

  .entry {
    position: relative;
    flex: 1;
    min-width: 120px;
  }

  .entry input {
    width: 100%;
    padding: 0;
    border: none;
    outline: none;
    background: transparent;
    color: var(--text-primary);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    line-height: 1.5;
  }

  .suggestions {
    position: absolute;
    top: calc(100% + 6px);
    left: -8px;
    z-index: 70;
    min-width: 280px;
    max-height: 260px;
    overflow-y: auto;
    margin: 0;
    padding: 4px;
    list-style: none;
    background: var(--bg-elevated);
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    box-shadow: var(--shadow-md);
  }

  .suggestions button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    width: 100%;
    padding: 5px 8px;
    border: none;
    border-radius: 5px;
    background: none;
    color: var(--text-primary);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .suggestions button.active,
  .suggestions button:hover { background: var(--accent-dim); }

  .s-name { font-size: var(--text-sm); }

  .s-address {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
</style>
