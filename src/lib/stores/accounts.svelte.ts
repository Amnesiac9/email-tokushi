import { api, type Account } from '$lib/api';
import { PREF_ACCOUNT_ORDER, readPref, writePref } from '$lib/stores/persist';

class AccountStore {
  /** In the user's order (sidebar, pickers, Favorites). */
  accounts        = $state<Account[]>([]);
  activeAccountId = $state<string | null>(null);
  loading         = $state(false);
  error           = $state<string | null>(null);

  get activeAccount(): Account | undefined {
    return this.accounts.find(a => a.id === this.activeAccountId);
  }

  /**
   * Short name to tell accounts apart where space is tight: the mail domain
   * without its suffix ("marsbytesapps"), or the whole address when two
   * accounts share a domain.
   */
  label(accountId: string): string {
    const email = this.accounts.find(a => a.id === accountId)?.email ?? '';
    const domain = email.split('@')[1]?.toLowerCase() ?? '';
    const shared = this.accounts.filter(a => a.email.split('@')[1]?.toLowerCase() === domain).length > 1;
    if (!domain || shared) return email;
    const parts = domain.split('.');
    return parts.length > 1 ? parts.slice(0, -1).join('.') : domain;
  }

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.accounts = this.sorted(await api.listAccounts());
      if (this.accounts.length > 0 && !this.activeAccountId) {
        this.activeAccountId = this.accounts[0].id;
      }
    } catch (e) {
      this.error = String(e);
    } finally {
      this.loading = false;
    }
  }

  /** Saved order first; accounts not in it keep the backend's order, last. */
  private sorted(list: Account[]): Account[] {
    const order = readPref<string[]>(PREF_ACCOUNT_ORDER) ?? [];
    const rank = (id: string) => {
      const i = order.indexOf(id);
      return i === -1 ? order.length : i;
    };
    return list.map((a, i) => ({ a, i })).sort((x, y) => rank(x.a.id) - rank(y.a.id) || x.i - y.i).map(x => x.a);
  }

  /** Move an account before another (`null` = to the end). */
  reorder(id: string, beforeId: string | null) {
    const moving = this.accounts.find(a => a.id === id);
    if (!moving || id === beforeId) return;
    const rest = this.accounts.filter(a => a.id !== id);
    const at = beforeId === null ? rest.length : rest.findIndex(a => a.id === beforeId);
    rest.splice(at === -1 ? rest.length : at, 0, moving);
    this.accounts = rest;
    writePref(PREF_ACCOUNT_ORDER, rest.map(a => a.id));
  }

  /** Move an account up (-1) or down (+1) one place. */
  move(id: string, by: -1 | 1) {
    const i = this.accounts.findIndex(a => a.id === id);
    const j = i + by;
    if (i === -1 || j < 0 || j >= this.accounts.length) return;
    const before = by < 0 ? this.accounts[j].id : (this.accounts[j + 1]?.id ?? null);
    this.reorder(id, before);
  }

  addAccount(account: Account) {
    this.accounts = [...this.accounts, account];
    this.activeAccountId = account.id;
  }

  removeAccount(id: string) {
    this.accounts = this.accounts.filter(a => a.id !== id);
    if (this.activeAccountId === id) {
      this.activeAccountId = this.accounts[0]?.id ?? null;
    }
  }
}

export const accountStore = new AccountStore();
