import { api, type Account } from '$lib/api';
import { PREF_ACCOUNT_ORDER, readPref, writePref } from '$lib/stores/persist';

class AccountStore {
  /** In the user's order (sidebar, pickers, Favorites). */
  accounts        = $state<Account[]>([]);
  activeAccountId = $state<string | null>(null);
  loading         = $state(false);
  error           = $state<string | null>(null);

  /** Accounts used for mail (mail sidebar, All Inboxes, From, notifications). */
  mailAccounts = $derived(this.accounts.filter(a => a.use_mail));
  /** Accounts whose calendars are used. */
  calendarAccounts = $derived(this.accounts.filter(a => a.use_calendar));

  get activeAccount(): Account | undefined {
    return this.accounts.find(a => a.id === this.activeAccountId);
  }

  /** What to call an account: its name if it has one, else its address. */
  name(account: Account | undefined): string {
    return account?.label?.trim() || account?.email || '';
  }

  nameOf(accountId: string): string {
    return this.name(this.accounts.find(a => a.id === accountId));
  }

  /**
   * Short name to tell accounts apart where space is tight: the mail domain
   * without its suffix ("example"), or the whole address when two
   * accounts share a domain.
   */
  label(accountId: string): string {
    const account = this.accounts.find(a => a.id === accountId);
    if (account?.label?.trim()) return account.label.trim();
    const email = account?.email ?? '';
    const domain = email.split('@')[1]?.toLowerCase() ?? '';
    // Mail views use this, so only mail accounts count.
    const shared = this.mailAccounts.filter(a => a.email.split('@')[1]?.toLowerCase() === domain).length > 1;
    if (!domain || shared) return email;
    const parts = domain.split('.');
    return parts.length > 1 ? parts.slice(0, -1).join('.') : domain;
  }

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.accounts = this.sorted(await api.listAccounts());
      if (this.mailAccounts.length > 0 && !this.activeAccountId) {
        this.activeAccountId = this.mailAccounts[0].id;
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

  /** Move an account up (-1) or down (+1) one place among `among` (the
   *  accounts a list shows; all of them by default). */
  move(id: string, by: -1 | 1, among: Account[] = this.accounts) {
    const i = among.findIndex(a => a.id === id);
    const j = i + by;
    if (i === -1 || j < 0 || j >= among.length) return;
    const before = by < 0 ? among[j].id : (among[j + 1]?.id ?? null);
    this.reorder(id, before);
  }

  /** The account as changed (name, what it's used for). */
  update(account: Account) {
    this.accounts = this.accounts.map(a => (a.id === account.id ? account : a));
  }

  addAccount(account: Account) {
    this.accounts = [...this.accounts, account];
    if (account.use_mail) this.activeAccountId = account.id;
  }

  removeAccount(id: string) {
    this.accounts = this.accounts.filter(a => a.id !== id);
    if (this.activeAccountId === id) {
      this.activeAccountId = this.mailAccounts[0]?.id ?? null;
    }
  }
}

export const accountStore = new AccountStore();
