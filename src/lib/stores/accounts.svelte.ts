import type { Account } from '$lib/utils/tauri';
import { listAccounts } from '$lib/utils/tauri';

class AccountStore {
  accounts = $state<Account[]>([]);
  activeAccountId = $state<string | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);

  get activeAccount(): Account | undefined {
    return this.accounts.find(a => a.id === this.activeAccountId);
  }

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.accounts = await listAccounts();
      if (this.accounts.length > 0 && !this.activeAccountId) {
        this.activeAccountId = this.accounts[0].id;
      }
    } catch (e) {
      this.error = String(e);
    } finally {
      this.loading = false;
    }
  }

  addAccount(account: Account) {
    this.accounts = [...this.accounts, account];
    if (!this.activeAccountId) this.activeAccountId = account.id;
  }

  removeAccount(id: string) {
    this.accounts = this.accounts.filter(a => a.id !== id);
    if (this.activeAccountId === id) {
      this.activeAccountId = this.accounts[0]?.id ?? null;
    }
  }
}

export const accountStore = new AccountStore();
