<script lang="ts">
  import Modal from './Modal.svelte';
  import { linkGuard } from '$lib/stores/linkGuard.svelte';
  import { siteOf } from '$lib/linkCheck';

  let copied = $state(false);

  /** The host split so its site (`paypal.com` in `login.paypal.com`) can stand out. */
  function hostParts(host: string): { prefix: string; site: string } {
    const site = siteOf(host);
    const at = host.length - site.length;
    return host.endsWith(site) && at >= 0 ? { prefix: host.slice(0, at), site } : { prefix: '', site: host };
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch (e) {
      console.error('Could not copy the link:', e);
    }
  }

  function close() {
    copied = false;
    linkGuard.cancel();
  }
</script>

{#if linkGuard.pending}
  {@const p = linkGuard.pending}
  {@const host = hostParts(p.target.hostname)}
  {@const warn = !!p.claimed || p.lookalike || p.userinfo}
  <Modal open={true} title={warn ? 'Check this link' : 'Open this link?'} onclose={close}>
    {#snippet body()}
      {#if p.claimed}
        <p class="lw-warn">
          The link's text says <strong>{p.claimed}</strong>, but it goes to <strong>{p.target.hostname}</strong>.
          Emails that do this are often phishing.
        </p>
      {/if}
      {#if p.lookalike}
        <p class="lw-warn">The site's name uses characters that can look like ordinary letters.</p>
      {/if}
      {#if p.userinfo}
        <p class="lw-warn">The address has text before an “@”. It isn't the site; the site comes after it.</p>
      {/if}

      <div class="lw-label">Goes to</div>
      <div class="lw-host">{host.prefix}<strong>{host.site}</strong></div>
      <p class="lw-url">{p.target.href}</p>
      {#if p.target.protocol === 'http:'}
        <p class="lw-note">Not encrypted (http).</p>
      {/if}
      {#if p.via}
        <p class="lw-note">Through {p.via}, which checks the address when it opens.</p>
      {/if}
    {/snippet}
    {#snippet footer()}
      <button class="modal-btn modal-btn-secondary lw-copy" onclick={() => copy(p.target.href)}>
        {copied ? 'Copied' : 'Copy address'}
      </button>
      <button class="modal-btn modal-btn-secondary" onclick={close}>Cancel</button>
      <button class="modal-btn {warn ? 'modal-btn-danger' : 'modal-btn-primary'}" onclick={() => linkGuard.proceed()}>
        {warn ? 'Open anyway' : 'Open in browser'}
      </button>
    {/snippet}
  </Modal>
{/if}

<style>
  .lw-warn {
    margin: 0 0 10px;
    padding: 6px 8px;
    border-left: 3px solid var(--color-error);
    border-radius: 2px;
    background: color-mix(in srgb, var(--color-error) 10%, transparent);
    font-size: var(--text-sm);
    color: var(--text-primary);
    line-height: 1.5;
  }

  .lw-label {
    margin-bottom: 2px;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .lw-host {
    margin-bottom: 6px;
    font-size: var(--text-md);
    color: var(--text-secondary);
    word-break: break-all;
  }

  .lw-host strong {
    color: var(--text-primary);
  }

  .lw-url {
    margin: 0;
    padding: 6px 8px;
    max-height: 7.5em;
    overflow-y: auto;
    border-radius: 4px;
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    line-height: 1.5;
    word-break: break-all;
    user-select: text;
  }

  .lw-note {
    margin: 6px 0 0;
    font-size: var(--text-xs);
    color: var(--text-secondary);
  }

  .lw-copy {
    margin-right: auto;
  }
</style>
