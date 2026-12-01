<script lang="ts">
  // People to invite: chips (click to switch required / optional), and a
  // box that suggests people from your mail and the server's directory.
  import { api, type Attendee, type EventPerson, type Invitee } from '$lib/api';

  let { attendees, accountId, responses = [], disabled = false, onchange }: {
    attendees:  Invitee[];
    accountId:  string;
    /** Their answers so far (an existing meeting). */
    responses?: Attendee[];
    disabled?:  boolean;
    onchange:   (attendees: Invitee[]) => void;
  } = $props();

  let text = $state('');
  let suggestions = $state<EventPerson[]>([]);
  let active = $state(0);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let asked = 0;

  const ADDRESS = /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/;

  function search(query: string) {
    if (timer) clearTimeout(timer);
    const q = query.trim();
    if (!q) {
      suggestions = [];
      return;
    }
    timer = setTimeout(async () => {
      const ticket = ++asked;
      try {
        const found = await api.suggestPeople(accountId, q);
        if (ticket !== asked) return;
        suggestions = found.filter(p => !attendees.some(a => a.address.toLowerCase() === p.address.toLowerCase()));
        active = 0;
      } catch (e) {
        console.error('Suggestions failed:', e);
      }
    }, 150);
  }

  function add(person: EventPerson) {
    if (attendees.some(a => a.address.toLowerCase() === person.address.toLowerCase())) return;
    onchange([...attendees, { name: person.name, address: person.address, kind: 'required' }]);
    text = '';
    suggestions = [];
  }

  /** Typed addresses ("a@b.c, Name <d@e.f>") become invitees. */
  function addTyped(): boolean {
    const parts = text.split(/[,;]/).map(p => p.trim()).filter(Boolean);
    const people: EventPerson[] = [];
    for (const part of parts) {
      const m = part.match(/^(.*)<([^>]+)>$/);
      const name = m ? m[1].trim().replace(/^"|"$/g, '') : '';
      const address = (m ? m[2] : part).trim();
      if (!ADDRESS.test(address)) return false;
      people.push({ name, address });
    }
    let next = [...attendees];
    for (const p of people) {
      if (!next.some(a => a.address.toLowerCase() === p.address.toLowerCase())) next = [...next, { ...p, kind: 'required' }];
    }
    onchange(next);
    text = '';
    suggestions = [];
    return true;
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'ArrowDown' && suggestions.length) {
      e.preventDefault();
      active = (active + 1) % suggestions.length;
    } else if (e.key === 'ArrowUp' && suggestions.length) {
      e.preventDefault();
      active = (active - 1 + suggestions.length) % suggestions.length;
    } else if (e.key === 'Enter' || e.key === 'Tab' || e.key === ',' || e.key === ';') {
      if (suggestions.length && e.key !== ',' && e.key !== ';') {
        e.preventDefault();
        add(suggestions[active]);
      } else if (text.trim() && addTyped()) {
        e.preventDefault();
      }
    } else if (e.key === 'Backspace' && !text && attendees.length) {
      onchange(attendees.slice(0, -1));
    } else if (e.key === 'Escape' && suggestions.length) {
      e.stopPropagation();
      suggestions = [];
    }
  }

  function toggleKind(i: number) {
    const a = attendees[i];
    if (a.kind === 'resource') return;
    onchange(attendees.map((x, j) => (j === i ? { ...x, kind: x.kind === 'required' ? 'optional' : 'required' } : x)));
  }

  function responseOf(address: string) {
    return responses.find(r => r.address.toLowerCase() === address.toLowerCase())?.response ?? 'none';
  }

  const MARK = { accepted: '✓', tentative: '?', declined: '✕', organizer: '★', not_responded: '', none: '' } as const;
</script>

<div class="attendees" class:disabled>
  {#each attendees as a, i (a.address)}
    {@const response = responseOf(a.address)}
    <span class="chip" class:optional={a.kind === 'optional'} title="{a.name ? `${a.name} <${a.address}>` : a.address}{a.kind === 'optional' ? ' (optional)' : ''}">
      {#if MARK[response]}<span class="mark mark-{response}">{MARK[response]}</span>{/if}
      <button class="chip-name" {disabled} onclick={() => toggleKind(i)} title={disabled ? undefined : 'Required or optional'}>
        {a.name || a.address}{#if a.kind === 'optional'}<span class="opt">optional</span>{/if}
      </button>
      {#if !disabled}
        <button class="chip-x" aria-label="Remove {a.name || a.address}" onclick={() => onchange(attendees.filter((_, j) => j !== i))}>×</button>
      {/if}
    </span>
  {/each}
  {#if !disabled}
    <div class="entry">
      <input
        placeholder={attendees.length ? 'Invite more people' : 'Invite people'}
        aria-label="Invite people"
        bind:value={text}
        oninput={() => search(text)}
        onkeydown={onKeydown}
        onblur={() => setTimeout(() => { if (text.trim()) addTyped(); suggestions = []; }, 150)}
      />
      {#if suggestions.length}
        <ul class="suggestions" role="listbox">
          {#each suggestions as p, i (p.address)}
            <li>
              <button
                role="option"
                aria-selected={i === active}
                class:active={i === active}
                onmousedown={(e) => { e.preventDefault(); add(p); }}
              >
                <span class="s-name">{p.name || p.address}</span>
                {#if p.name}<span class="s-address">{p.address}</span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</div>

<style>
  .attendees {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    min-height: 30px;
    padding: 3px 6px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
  }

  .attendees.disabled {
    background: transparent;
    border-color: transparent;
    padding-left: 0;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 4px 1px 8px;
    border-radius: 12px;
    background: var(--accent-dim);
    font-size: calc(12px * var(--text-scale));
  }

  .chip.optional {
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--accent-border);
  }

  .chip-name {
    border: none;
    background: none;
    padding: 0;
    color: var(--text-primary);
    font: inherit;
    cursor: pointer;
  }

  .chip-name:disabled {
    cursor: default;
  }

  .opt {
    margin-left: 4px;
    color: var(--text-tertiary);
    font-size: calc(11px * var(--text-scale));
  }

  .chip-x {
    border: none;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
    font-size: calc(13px * var(--text-scale));
    line-height: 1;
    padding: 0 3px;
  }

  .mark {
    font-size: calc(11px * var(--text-scale));
    font-weight: 700;
  }

  .mark-accepted { color: var(--color-success); }
  .mark-declined { color: var(--color-error); }
  .mark-tentative { color: var(--color-warning); }
  .mark-organizer { color: var(--accent); }

  .entry {
    position: relative;
    flex: 1;
    min-width: 160px;
  }

  .entry input {
    width: 100%;
    height: 24px;
    border: none;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: calc(13px * var(--text-scale));
    outline: none;
  }

  .suggestions {
    position: absolute;
    top: calc(100% + 4px);
    left: -6px;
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
  .suggestions button:hover {
    background: var(--accent-dim);
  }

  .s-name {
    font-size: calc(13px * var(--text-scale));
  }

  .s-address {
    font-size: calc(11.5px * var(--text-scale));
    color: var(--text-tertiary);
  }
</style>
