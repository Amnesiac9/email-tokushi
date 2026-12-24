import { MediaQuery } from 'svelte/reactivity';
import type { MessageSort } from '$lib/api';
import { PREF_SETTINGS, readPref, writePref } from '$lib/stores/persist';
import { normalizeEmailColors } from '$lib/emailColors';
import { DEFAULT_VIEWER_ACTIONS, type ViewerActionId } from '$lib/viewerActions';
import { DEFAULT_THEME, THEMES, themeOption, type ColorTheme, type EmailDarkPalette } from '$lib/themes';
import { softColor } from '$lib/avatars';

/** App colour theme: follow the OS, or force light / dark. */
export type AppTheme = 'system' | 'light' | 'dark';

/** How email bodies are rendered: match the app theme, or force light / dark. */
export type EmailTheme = 'app' | 'light' | 'dark';

/**
 * Interface sizes (Appearance → UI size): the whole window scales, text and all.
 * On top of the system's display scale (and on Linux Large Text, which WebKitGTK applies itself).
 */
export const UI_SCALES: { value: number; label: string }[] = [
  { value: 0.9,  label: '90%' },
  { value: 1,    label: '100%' },
  { value: 1.15, label: '115%' },
  { value: 1.3,  label: '130%' },
  { value: 1.5,  label: '150%' },
];

// On Linux, tao copies the desktop portal's color-scheme into GTK, which
// WebKitGTK reports here (live changes included).
const systemDark = new MediaQuery('(prefers-color-scheme: dark)');

export interface GeneralSettings {
  markReadAfter:         number;   // seconds; 0 = instantly, -1 = never
  previewLines:          number;   // 1 | 2 | 3
  defaultFormat:         'html' | 'plaintext';
  replyFormat:           'same' | 'html';
  /**
   * Desktop notifications for new Inbox mail (accounts can opt out).  The
   * backend reads these keys from the saved `settings` pref
   * (`MailService::new_mail_notice`).
   */
  notifyNewMail:         boolean;
  notificationPreview:   'full' | 'subject' | 'count';
  /** New mail while Windows is locked or idle. */
  awayNotifications:     'summary' | 'skip' | 'usual';
  /**
   * Desktop notifications for event reminders.  The backend reads it from
   * the saved `settings` pref (`calendar::reminders`).
   */
  eventReminders:        boolean;
  /** A dot on the tray icon for unread Inbox mail (in the accounts that notify)... */
  trayUnread:            boolean;
  /**
   * ...that arrived since the window was last in front ('new'), or any of it
   * ('unread').  The backend tracks arrivals and the window (`tray.rs`).
   */
  trayDot:               'new' | 'unread';
  compactList:           boolean;
  /** Tags in the message list: a tag icon in the row's corner, or their names as chips (Outlook-style) before the preview. */
  tagStyle:              'icon' | 'chips';
  /** Group the list by conversation (replies in Sent included). */
  conversationView:      boolean;
  /** Accounts left out of All Inboxes (new accounts are included). */
  unifiedExcluded:       string[];
  /** Replies open over the whole reading pane (else under the message). */
  replyFullPane:         boolean;
  /** Actions on the reading pane's bar, in order (the rest are under "More"). */
  viewerActions:         ViewerActionId[];
  /** Remote images in emails: blocked until allowed (privacy), or always loaded. */
  remoteImages:          'ask' | 'always';
  /** Senders (lower-case addresses) whose emails always load remote images. */
  imageSenders:          string[];
  /**
   * Received attachments can't be opened, saved or forwarded (names are
   * still shown).  The backend enforces it too: it reads this key from the
   * saved `settings` pref (`MailService::attachments_blocked`).
   */
  blockAttachments:      boolean;
  dateFormat:            'relative' | 'absolute';
  appTheme:              AppTheme;
  /** Colour tint (src/lib/themes.ts), independent of light / dark. */
  colorTheme:            ColorTheme;
  emailTheme:            EmailTheme;
  /** Scale of the whole interface (one of `UI_SCALES`; 1 = normal). */
  uiScale:               number;
  /**
   * Switch between Mail and Calendar with the sidebar's title (a menu),
   * icons in its place, or an icon bar down the left edge.
   */
  modeSwitcher:          'title' | 'icons' | 'rail';
  /** Next to each account: its provider's logo, its first letter (in the account's colour), or nothing. */
  accountIcons:          'logos' | 'letters' | 'none';
  /** A round icon with the sender's initials, in a soft colour of their own, by each message. */
  senderAvatars:         boolean;
  /**
   * An open message shows beside the list ('right'), or in its place
   * ('fill'): the list then fills the window, one line per message.
   */
  readingPane:           'right' | 'fill';
  listSort:              MessageSort;
  /** Closing the window hides it in the tray; Tokushi keeps running and syncing. */
  closeToTray:           boolean;
  /** Minimizing the window hides it in the tray (where the desktop reports minimizing). */
  minimizeToTray:        boolean;
  /** Look for new releases at startup and once a day (installing always asks first). */
  autoUpdate:            boolean;
  /** Typing an emoticon such as :) in the editor puts in its emoji (🙂). */
  autoEmoji:             boolean;
  /** An email that suggests a time ("How about 1pm today?") gets a bar to schedule it. */
  suggestMeetings:       boolean;
  /**
   * A message in another language: offer to translate it (a bar above it),
   * translate it as it opens, or do nothing.  Translation runs on this
   * computer (src/lib/translate).
   */
  translateMode:         'ask' | 'always' | 'off';
  /** The language messages are translated into ('' = the system's). */
  translateTo:           string;
  /** Languages never offered for translation (model codes: 'fr', 'zh-Hant'). */
  neverTranslate:        string[];
}

export interface AccountSettings {
  signature:     string;           // HTML
  signatureMode: 'new' | 'all';
  /**
   * Report phishing also forwards the message, attached, to this address
   * ('' = don't).  The backend reads it from the saved `settings` pref
   * (`MailService::phishing_report_address`).
   */
  phishingReportTo: string;
  /** New mail here shows notifications and counts toward the tray dot (backend reads it too). */
  notify: boolean;
  /** Seconds a sent message waits, with a countdown to cancel it (0 = sends at once). */
  sendDelay: number;
  /** The account's letter icon colour (null: a soft colour picked for it). */
  iconColor: string | null;
}

const ACCOUNT_DEFAULTS: AccountSettings = {
  signature: '', signatureMode: 'new', phishingReportTo: '', notify: true, sendDelay: 0, iconColor: null,
};

interface StorageShape {
  defaultAccountId: string | null;
  general:          GeneralSettings;
  accounts:         Record<string, AccountSettings>;
}

const DEFAULTS: StorageShape = {
  defaultAccountId: null,
  general: {
    markReadAfter:        0,  // 0 = instantly, >0 = seconds delay, -1 = never
    previewLines:         2,
    defaultFormat:        'html',
    replyFormat:          'same',
    notifyNewMail:        true,
    notificationPreview:  'full',
    awayNotifications:    'summary',
    eventReminders:       true,
    trayUnread:           true,
    trayDot:              'new',
    compactList:         false,
    tagStyle:             'chips',
    conversationView:     true,
    unifiedExcluded:      [],
    replyFullPane:        true,
    viewerActions:        DEFAULT_VIEWER_ACTIONS,
    remoteImages:         'ask',
    imageSenders:         [],
    blockAttachments:     false,
    dateFormat:           'relative',
    appTheme:             'system',
    colorTheme:           DEFAULT_THEME,
    emailTheme:           'app',
    uiScale:              1,
    modeSwitcher:         'icons',
    accountIcons:         'letters',
    senderAvatars:        true,
    readingPane:          'right',
    listSort:             'newest',
    closeToTray:          true,
    minimizeToTray:       false,
    autoUpdate:           true,
    autoEmoji:            true,
    suggestMeetings:      true,
    translateMode:        'ask',
    translateTo:          '',
    neverTranslate:       [],
  },
  accounts: {},
};

function load(): StorageShape {
  const stored = readPref<Partial<StorageShape>>(PREF_SETTINGS);
  const general = { ...DEFAULTS.general, ...(stored?.general ?? {}) };
  // Briefly saved as 'system' before the app had its own theme.
  if ((general.emailTheme as string) === 'system') general.emailTheme = 'app';
  // Brass was briefly called Graphite.
  if ((general.colorTheme as string) === 'graphite') general.colorTheme = 'brass';
  if (!THEMES.some(t => t.id === general.colorTheme)) general.colorTheme = DEFAULT_THEME;
  // Briefly a text-only size.
  const textScale = (general as Partial<{ textScale: number }>).textScale;
  if (textScale !== undefined && (stored?.general as Partial<GeneralSettings> | undefined)?.uiScale === undefined) general.uiScale = textScale;
  delete (general as Partial<{ textScale: number }>).textScale;
  if (!UI_SCALES.some(s => s.value === general.uiScale)) general.uiScale = 1;
  // Placeholder from before notifications worked (off by default; never read).
  delete (general as Partial<{ notificationsEnabled: boolean }>).notificationsEnabled;
  return {
    defaultAccountId: stored?.defaultAccountId ?? null,
    general,
    accounts:         stored?.accounts ?? {},
  };
}

class SettingsStore {
  defaultAccountId = $state<string | null>(null);
  general          = $state<GeneralSettings>({ ...DEFAULTS.general });
  private _accounts = $state<Record<string, AccountSettings>>({});

  /**
   * Saved settings are loaded into this instance.  A store that never was
   * (a dev hot reload swaps in a fresh one) must not save its defaults over
   * them.
   */
  private hydrated = false;

  /** Load saved settings.  Call once after `loadPersistedState()`. */
  hydrate() {
    this.hydrated = true;
    const data = load();
    this.defaultAccountId = data.defaultAccountId;
    this.general          = data.general;
    this._accounts        = data.accounts;
    // Signatures copied from a dark-mode view carry colours that only work
    // on dark backgrounds; clean saved ones once.
    let cleaned = false;
    for (const s of Object.values(this._accounts)) {
      const sig = s.signature ? normalizeEmailColors(s.signature) : s.signature;
      if (sig !== s.signature) {
        s.signature = sig;
        cleaned = true;
      }
    }
    if (cleaned) this._save();
  }

  /** Default to the first account if none has been chosen yet. */
  init(firstAccountId: string) {
    if (this.defaultAccountId) return;
    this.defaultAccountId = firstAccountId;
    this._save();
  }

  // ── Default account ────────────────────────────────────────────────────────

  setDefaultAccount(id: string) {
    this.defaultAccountId = id;
    this._save();
  }

  // ── General settings ───────────────────────────────────────────────────────

  setGeneral(patch: Partial<GeneralSettings>) {
    Object.assign(this.general, patch);
    this._save();
  }

  /** Whether the app renders dark, resolving 'system' against the OS. */
  get appDark(): boolean {
    const theme = this.general.appTheme;
    return theme === 'system' ? systemDark.current : theme === 'dark';
  }

  /** Whether email bodies render dark. */
  get emailDark(): boolean {
    const theme = this.general.emailTheme;
    return theme === 'app' ? this.appDark : theme === 'dark';
  }

  /** Colours for emails shown dark, from the colour theme. */
  get emailPalette(): EmailDarkPalette {
    return themeOption(this.general.colorTheme).dark;
  }

  // ── Per-account settings ───────────────────────────────────────────────────

  getAccountSettings(id: string): AccountSettings {
    return { ...ACCOUNT_DEFAULTS, ...this._accounts[id] };
  }

  /** The colour of an account's letter icon: chosen, or its own soft colour. */
  accountColor(id: string): string {
    return this._accounts[id]?.iconColor || softColor(id);
  }

  setAccountSettings(id: string, patch: Partial<AccountSettings>) {
    const current = this.getAccountSettings(id);
    if (patch.signature) patch = { ...patch, signature: normalizeEmailColors(patch.signature) };
    this._accounts[id] = { ...current, ...patch };
    this._save();
  }

  // ── Persistence ────────────────────────────────────────────────────────────

  private _save() {
    if (!this.hydrated) return;
    const data: StorageShape = {
      defaultAccountId: this.defaultAccountId,
      general:          this.general,
      accounts:         this._accounts,
    };
    writePref(PREF_SETTINGS, data);
  }
}

export const settingsStore = new SettingsStore();
