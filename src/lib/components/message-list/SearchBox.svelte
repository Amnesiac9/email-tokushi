<script lang="ts">
  // The search box, with suggestions as you type (as Outlook's): people you
  // mail with (completing an address), search properties, recent searches.
  import { tick } from 'svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import { api } from '$lib/api';
  import { initials, softColor } from '$lib/avatars';
  import { PERSON_KEYS, SEARCH_OPERATORS, replaceToken, tokenAt, type SearchToken } from '$lib/search';
  import { searchStore } from '$lib/stores/search.svelte';
  import type { IconName } from '$lib/components/ui/icons';

  let {
    value,
    placeholder,
    busy = false,
    inline = false,
    inputEl = $bindable(null),
    oninput,
    onsearch,
    onclose,
  }: {
    value:       string;
    placeholder: string;
    /** The server is being searched too. */
    busy?:       boolean;
    /** A field in the list's header (when it's wide), always there; else a row under it. */
    inline?:     boolean;
    inputEl?:    HTMLInputElement | null;
    /** Typing (the list searches after a pause). */
    oninput:     (text: string) => void;
    /** Search now (Enter, or a suggestion picked). */
    onsearch:    (text: string) => void;
    onclose:     () => void;
  } = $props();

  interface Suggestion {
    kind:   'person' | 'operator' | 'recent';
    key:    string;
    label:  string;
    detail: string;
    icon?:  IconName;
    /** Person: initials and colour. */
    avatar?: { text: string; color: string };
    apply:  () => void;
  }

  let open = $state(false);
  let active = $state(-1);
  let people = $state<{ name: string; address: string }[]>([]);
  let token = $state<SearchToken>({ start: 0, end: 0, key: null, value: '' });
  let peopleTimer: ReturnType<typeof setTimeout> | null = null;
  let peopleFor = '';

  /** The text the suggestions are for (the word at the cursor). */
  function readToken() {
    const el = inputEl;
    token = tokenAt(value, el?.selectionStart ?? value.length);
    const personValue = token.key ? (PERSON_KEYS.includes(token.key) ? token.value : '') : token.value;
    const wanted = personValue.trim().length >= (token.key ? 1 : 2) ? personValue.trim() : '';
    if (wanted === peopleFor) return;
    peopleFor = wanted;
    if (peopleTimer) clearTimeout(peopleTimer);
    if (!wanted) {
      people = [];
      return;
    }
    peopleTimer = setTimeout(async () => {
      try {
        const found = await api.searchPeople(wanted, 6);
        if (peopleFor === wanted) people = found;
      } catch {
        people = [];
      }
    }, 120);
  }

  const suggestions = $derived.by((): Suggestion[] => {
    const list: Suggestion[] = [];
    const t = token;
    for (const p of people) {
      const key = t.key && PERSON_KEYS.includes(t.key) ? t.key : null;
      list.push({
        kind: 'person',
        key: `p:${p.address}`,
        label: p.name || p.address,
        detail: p.name ? p.address : '',
        avatar: { text: initials(p.name, p.address), color: softColor(p.address) },
        apply: () => pick(key ? `${key}:${p.address}` : p.address, true),
      });
    }
    // Properties: "fr" → from:
    const typed = t.key === null ? t.value.toLowerCase() : '';
    if (typed && /^[a-z]+$/.test(typed)) {
      for (const op of SEARCH_OPERATORS.filter(o => o.key.startsWith(typed) && o.key !== typed).slice(0, 4)) {
        list.push({
          kind: 'operator',
          key: `o:${op.key}`,
          label: op.key,
          detail: `${op.hint} · ${op.example}`,
          icon: 'search',
          apply: () => pick(op.key, !op.key.endsWith(':')),
        });
      }
    }
    // Recent searches (all of them while the box is empty).
    const text = value.trim().toLowerCase();
    const recent = searchStore.recent.filter(r => !text || (r.toLowerCase().startsWith(text) && r.toLowerCase() !== text));
    for (const r of recent.slice(0, text ? 3 : 6)) {
      list.push({
        kind: 'recent',
        key: `r:${r}`,
        label: r,
        detail: '',
        icon: 'history',
        apply: () => {
          oninput(r);
          onsearch(r);
          searchStore.remember(r);
          close();
        },
      });
    }
    return list;
  });

  /** Put a suggestion in place of the word at the cursor; `run` searches. */
  async function pick(replacement: string, run: boolean) {
    const { text, cursor } = replaceToken(value, token, replacement);
    const next = run ? text : text.replace(/ $/, '');
    oninput(next);
    await tick();
    inputEl?.focus();
    inputEl?.setSelectionRange(Math.min(cursor, next.length), Math.min(cursor, next.length));
    active = -1;
    if (run) {
      onsearch(next);
      searchStore.remember(next);
      close();
    } else {
      readToken();
    }
  }

  function close() {
    open = false;
    active = -1;
  }

  function onInput(e: Event) {
    oninput((e.target as HTMLInputElement).value);
    open = true;
    active = -1;
    tick().then(readToken);
  }

  function onKeydown(e: KeyboardEvent) {
    const n = suggestions.length;
    if (e.key === 'ArrowDown' && open && n) {
      e.preventDefault();
      active = (active + 1) % n;
    } else if (e.key === 'ArrowUp' && open && n) {
      e.preventDefault();
      active = active <= 0 ? n - 1 : active - 1;
    } else if ((e.key === 'Enter' || e.key === 'Tab') && open && active >= 0 && active < n) {
      e.preventDefault();
      suggestions[active].apply();
    } else if (e.key === 'Enter') {
      onsearch(value);
      searchStore.remember(value);
      close();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      if (open && n) close();
      else onclose();
    }
  }
</script>

<div class="search-box" class:in-header={inline}>
  <div class="search-row">
    <Icon name="search" size={13} />
    <input
      bind:this={inputEl}
      class="search-input"
      type="search"
      {placeholder}
      {value}
      spellcheck="false"
      autocomplete="off"
      role="combobox"
      aria-expanded={open && suggestions.length > 0}
      aria-controls="search-suggestions"
      aria-autocomplete="list"
      oninput={onInput}
      onkeydown={onKeydown}
      onfocus={() => { open = true; readToken(); }}
      onblur={() => setTimeout(close, 120)}
      onclick={readToken}
    />
    {#if busy}
      <svg class="search-spin" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
        <title>Searching the server for older mail</title>
        <path d="M21 12a9 9 0 1 1-9-9"/>
      </svg>
    {/if}
    {#if !inline || value}
      <button type="button" class="search-clear" aria-label={inline ? 'Clear search' : 'Close search'} title="{inline ? 'Clear' : 'Close'} search (Esc)" onclick={onclose}>×</button>
    {/if}
  </div>

  {#if open && suggestions.length}
    <div class="suggestions" id="search-suggestions" role="listbox" aria-label="Suggestions">
      {#each suggestions as s, i (s.key)}
        {#if i === 0 || suggestions[i - 1].kind !== s.kind}
          <div class="sugg-heading">{s.kind === 'person' ? 'People' : s.kind === 'operator' ? 'Search for' : 'Recent searches'}</div>
        {/if}
        <!-- svelte-ignore a11y_click_events_have_key_events (keys: the input's arrows / Enter) -->
        <div
          class="sugg"
          class:active={i === active}
          role="option"
          tabindex="-1"
          aria-selected={i === active}
          onmousedown={(e) => e.preventDefault()}
          onclick={s.apply}
          onmouseenter={() => (active = i)}
        >
          {#if s.avatar}
            <Avatar text={s.avatar.text} color={s.avatar.color} size={22} />
          {:else if s.icon}
            <span class="sugg-icon"><Icon name={s.icon} size={13} /></span>
          {/if}
          <span class="sugg-text">
            <span class="sugg-label">{s.label}</span>
            {#if s.detail}<span class="sugg-detail">{s.detail}</span>{/if}
          </span>
          {#if s.kind === 'recent'}
            <button
              type="button"
              class="sugg-forget"
              title="Remove from recent searches"
              aria-label="Remove from recent searches"
              onmousedown={(e) => e.preventDefault()}
              onclick={(e) => { e.stopPropagation(); searchStore.forget(s.label); }}
            ><Icon name="close" size={10} strokeWidth={2.5} /></button>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .search-box {
    position: relative;
    flex-shrink: 0;
    z-index: 30;
  }

  .search-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px 6px 12px;
    border-bottom: 1px solid var(--border-subtle);
    color: var(--text-tertiary);
  }

  /* In the header: a field of its own. */
  .search-box.in-header {
    flex: 0 1 340px;
    min-width: 180px;
    margin-left: auto;
    font-weight: var(--weight-normal);
  }
  .search-box.in-header .search-row {
    height: 28px;
    padding: 0 8px 0 9px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    /* A shade under the list's header (as the calendar's field is under its own). */
    background: var(--bg-elevated);
  }
  .search-box.in-header .search-row:focus-within {
    border-color: var(--accent-border);
    color: var(--text-secondary);
  }
  .search-box.in-header .suggestions {
    top: calc(100% + 4px);
    left: 0;
    right: 0;
    min-width: 300px;
    border-radius: 8px;
  }

  .search-input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    user-select: text;
  }

  .search-input::-webkit-search-cancel-button { display: none; }

  .search-spin {
    flex-shrink: 0;
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin { to { transform: rotate(360deg); } }

  .search-clear {
    border: none;
    background: none;
    color: var(--text-tertiary);
    font-size: 15px;
    line-height: 1;
    cursor: pointer;
    padding: 0 2px;
  }

  .search-clear:hover { color: var(--text-primary); }

  .suggestions {
    position: absolute;
    top: calc(100% - 1px);
    left: 6px;
    right: 6px;
    max-height: 360px;
    overflow-y: auto;
    padding: 4px;
    border: 1px solid var(--border-muted);
    border-radius: 0 0 8px 8px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md);
  }

  .sugg-heading {
    padding: 6px 8px 3px;
    font-size: 10px;
    font-weight: var(--weight-semibold);
    letter-spacing: var(--tracking-wide);
    text-transform: uppercase;
    color: var(--text-tertiary);
  }

  .sugg {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border-radius: 5px;
    cursor: pointer;
    font-size: var(--text-sm);
  }

  .sugg.active { background: var(--accent-dim); }

  .sugg-icon {
    display: flex;
    justify-content: center;
    width: 22px;
    color: var(--text-tertiary);
  }

  .sugg-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }

  .sugg-label,
  .sugg-detail {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sugg-label { color: var(--text-primary); }

  .sugg-detail {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .sugg-forget {
    display: flex;
    padding: 3px;
    border: none;
    border-radius: 3px;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
    opacity: 0;
  }

  .sugg:hover .sugg-forget,
  .sugg.active .sugg-forget { opacity: 1; }

  .sugg-forget:hover { color: var(--text-primary); background: var(--bg-hover, var(--bg-elevated)); }
</style>
