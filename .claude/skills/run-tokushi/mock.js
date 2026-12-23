// Stands in for the Tauri bridge (window.__TAURI_INTERNALS__) so the Svelte
// frontend runs in a plain browser.  Injected before the app loads by
// driver.mjs.  Fictional, demo-like data dated around today.
//
// URL flags (driver --query):  ?rail       icon bar instead of the title switcher
//                               ?autherror  calendar permission missing (Sign in again)
//                               ?empty      no accounts at all
//                               ?senddelay  the Outlook account delays sending by 10 s
//
// Translation: a French email in the Outlook Inbox ("Devis pour le salon de
// Lyon") gets the translate bar.  The engine is faked (a phrasebook in a
// stand-in Worker); the first translation "downloads" for about a second.
//
// window.__emit(payload) sends a core event to the page, e.g. a reminder:
//   __emit({ type: 'reminders', reminders: [{ event_id: 1, account_id: 'work', title: 'Standup',
//     start: new Date(Date.now() + 5 * 60e3).toISOString(), end: ..., all_day: false, location: '', online_url: null }] })
//
// Commands without a handler return [] (list_* / load_*) or null.  When a
// screen needs a real shape, add a handler below; names are the snake_case
// command names in src/lib/api/bindings.ts.
(() => {
  const params = new URLSearchParams(location.search);
  const callbacks = new Map();
  let nextId = 1;

  // ── Dates ──────────────────────────────────────────────────────────────
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const addD = (d, n) => { const x = new Date(d); x.setDate(x.getDate() + n); return x; };
  // Monday of the week on screen (en-US weeks start on Sunday, so on a
  // Sunday that's tomorrow).
  const monday = addD(today, today.getDay() === 0 ? 1 : 1 - today.getDay());
  const wd = n => addD(monday, n);
  const iso = d => d.toISOString().replace(/\.\d{3}Z$/, 'Z');
  const at = (d, h, m = 0) => { const x = new Date(d); x.setHours(h, m, 0, 0); return iso(x); };
  const ago = minutes => iso(new Date(Date.now() - minutes * 60_000));
  const p2 = n => String(n).padStart(2, '0');
  const floating = d => `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}T00:00:00Z`;

  // ── People and accounts ────────────────────────────────────────────────
  const ME = { name: 'Alex Rivera', address: 'alex@kumostudio.example' };
  // Zoom writes "Dec 10, 2026 10:00 AM".
  const zoomTime = (() => {
    const d = new Date(new Date(Date.now()).setHours(0, 0, 0, 0));
    d.setDate(d.getDate() + ((4 - d.getDay() + 7) % 7 || 7));
    return `${d.toLocaleDateString('en-US', { month: 'short' })} ${d.getDate()}, ${d.getFullYear()} 10:00 AM`;
  })();
  const MINA = { name: 'Mina Okada', address: 'mina@kumostudio.example' };
  const JUN = { name: 'Jun Sato', address: 'jun@kumostudio.example' };
  const PRIYA = { name: 'Priya Nair', address: 'priya@kumostudio.example' };
  const DANA = { name: 'Dana Whitfield', address: 'dana@harborandpine.example' };
  const KIM = { name: 'Kim Laurent', address: 'kim@atelier-laurent.example' };
  const ZOHO = { name: 'Alex Rivera', address: 'alex@riveradesign.example' };

  const cfg = { imap: { host: 'imap.example', port: 993, security: 'tls' }, smtp: { host: 'smtp.example', port: 465, security: 'tls' }, username: '', auth: 'password' };
  const acct = (id, email, provider, config, extra = {}) =>
    ({ id, email, display_name: ME.name, provider, config, label: null, use_mail: true, use_calendar: true, ...extra });
  const accounts = params.has('empty') ? [] : [
    acct('work', ME.address, 'outlook', { ...cfg, auth: 'microsoft' }),
    acct('home', 'alex@hoshi.example', 'gmail', cfg, { use_calendar: false }),
    acct('zoho', ZOHO.address, 'zoho', { ...cfg, calendar_url: null }),
    // A Microsoft account with the Zoho address, for its Teams calendar only.
    acct('teams', ZOHO.address, 'outlook', { ...cfg, auth: 'microsoft' }, { label: 'Teams', use_mail: false }),
  ];
  const folders = [
    { id: 'inbox', name: 'Inbox', delimiter: '/', special_use: 'Inbox', unread_count: 2, total_count: null, system: true },
    { id: 'drafts', name: 'Drafts', delimiter: '/', special_use: 'Drafts', unread_count: 0, total_count: 0, system: true },
    { id: 'sent', name: 'Sent', delimiter: '/', special_use: 'Sent', unread_count: 0, total_count: 0, system: true },
    { id: 'archive', name: 'Archive', delimiter: '/', special_use: 'Archive', unread_count: 0, total_count: 0, system: true },
    { id: 'trash', name: 'Deleted Items', delimiter: '/', special_use: 'Trash', unread_count: 0, total_count: 0, system: true },
    { id: 'clients', name: 'Clients', delimiter: '/', special_use: null, unread_count: 0, total_count: 0, system: false },
  ];

  // ── Mail ───────────────────────────────────────────────────────────────
  let msgId = 1;
  const msg = (account_id, from, subject, minutesAgo, preview, extra = {}) => ({
    id: msgId++, account_id, folder_id: 'inbox', subject, from_name: from.name, from_address: from.address,
    date: ago(minutesAgo), is_read: true, is_flagged: false, is_pinned: false, is_completed: false,
    has_attachments: false, preview, internet_message_id: null, tags: [], conversation_id: null,
    thread_count: 1, response: null, to_addresses: `${ME.name} <${ME.address}>`, cc_addresses: '', ...extra,
  });
  const messages = [
    msg('work', DANA, 'Logo shortlist for Wednesday', 25, 'Hi Alex, attached are the three directions we liked most. Could you bring printed proofs?', { is_read: false, has_attachments: true, tags: ['Client'] }),
    msg('work', MINA, 'Offsite plan: Hakone', 95, 'Train leaves at 8:10 from Shinjuku. Rooms are booked; dinner is at the ryokan.', { is_read: false, is_pinned: true }),
    msg('work', MINA, 'Invitation: Q1 budget', 40, 'Let\u2019s go through the Q1 budget together before it goes to the partners.', { is_read: false }),
    msg('work', JUN, 'Re: Sprint retro agenda', 60 * 5, 'Added two items about the release checklist. Feel free to reorder.',
      { conversation_id: 'retro', thread_count: 2, internet_message_id: '<retro-2@kumo.example>' }),
    msg('work', ME, 'Sprint retro agenda', 60 * 8, 'Here is a first go at the agenda for Friday.',
      { folder_id: 'sent', conversation_id: 'retro', thread_count: 2, internet_message_id: '<retro-1@kumo.example>', to_addresses: `${JUN.name} <${JUN.address}>` }),
    // A reply drafted on another device (in Drafts; the retro conversation shows it).
    msg('work', ME, 'Re: Sprint retro agenda', 60 * 2, 'Thanks Jun, both make sense. I would also add',
      { folder_id: 'drafts', conversation_id: 'retro', thread_count: 2, internet_message_id: '<retro-draft@kumo.example>', to_addresses: `${JUN.name} <${JUN.address}>` }),
    // Answered (the list shows a reply / forward arrow).
    msg('work', PRIYA, 'Lunch Wednesday?', 60 * 26, 'Bento & Co. at 12:30? I can book a table.', { is_flagged: true, response: { kind: 'replied', date: ago(60 * 25) } }),
    msg('work', MINA, 'Q1 budget draft', 60 * 50, 'First pass at the numbers, with the new tooling line.', { tags: ['Finance'], response: { kind: 'forwarded', date: ago(60 * 48) } }),
    msg('home', { name: 'Hoshi Books', address: 'orders@hoshibooks.example' }, 'Your order has shipped', 40, 'Your copy of "The Calendar Year" is on its way.', { is_read: false }),
    msg('home', { name: 'Kai Rivera', address: 'kai@family.example' }, 'Dinner on Sunday', 60 * 30, 'Mum says 6 pm. Bring dessert?'),
    // A fixed-width newsletter, wider than the reading pane (shrinks to fit).
    msg('home', { name: 'Hoshi Books', address: 'news@hoshibooks.example' }, 'Winter reading list', 60 * 52, 'Twelve books for long evenings, picked by our staff.', {
      html: `<table width="900" cellpadding="0" cellspacing="0" style="min-width: 900px; font-family: Georgia, serif; border-collapse: collapse"><tr>
        <td colspan="3" style="background:#2d3e50; color:#fff; padding:28px; font-size:28px">Hoshi Books · Winter reading list</td></tr><tr>
        ${['The Calendar Year', 'Snow Country Days', 'A Lantern in Kyoto'].map(t => `<td width="300" style="padding:20px; vertical-align:top; border:1px solid #ddd"><div style="height:120px; background:#c8a882"></div><h3>${t}</h3><p>Picked by our staff for long evenings. Read the first chapter on our site.</p></td>`).join('')}
        </tr><tr><td colspan="3" style="padding:16px; text-align:right; color:#888">Unsubscribe at the far right edge →</td></tr></table>`,
    }),
    // In French, with an English reply quoted under it (translate bar).
    msg('work', { name: 'Camille Dubois', address: 'camille@atelier-lumiere.example' }, 'Devis pour le salon de Lyon', 70,
      'Bonjour Alex, merci pour votre message. Vous trouverez ci-joint le devis pour le stand.', {
      is_read: false,
      html: `<div style="font-family: Calibri, sans-serif; font-size: 11pt">
        <p>Bonjour Alex,</p>
        <p>Merci pour votre message. Vous trouverez ci-joint le devis pour le stand du salon de Lyon.</p>
        <p>Nous pouvons livrer les panneaux <b>le 14 mars</b> au plus tard. Pourriez-vous nous confirmer les dimensions avant vendredi ?</p>
        <p>Bien cordialement,<br>Camille Dubois<br><span style="color:#888">Atelier Lumière</span></p>
        <div id="appendonsend"></div><hr>
        <div id="divRplyFwdMsg"><b>From:</b> Alex Rivera<br><b>Sent:</b> Monday<br><b>Subject:</b> Stand for the Lyon fair</div>
        <p>Hi Camille, could you send us a quote for a 6 × 3 m stand? Thanks, Alex</p>
      </div>`,
    }),
    // An emailed invitation (iCalendar), not in the Zoho calendar yet.
    msg('zoho', KIM, 'Invitation: Portfolio review', 15, 'Kim Laurent invited you to Portfolio review.', { is_read: false, has_attachments: true, to_addresses: `${ZOHO.name} <${ZOHO.address}>` }),
    // A Zoom invitation pasted into an email (meeting details in the text: Add to calendar).
    msg('work', ME, 'Zoom link', 10, 'Alex Rivera is inviting you to a scheduled Zoom meeting.', {
      html: `<div style="font-family: sans-serif"><p>Alex Rivera is inviting you to a scheduled Zoom meeting. Topic: Harbor &amp; Pine kickoff
        Time: ${zoomTime} Pacific Time (US and Canada) Join Zoom Meeting
        <a href="https://us05web.zoom.us/j/81009647265?pwd=x">https://us05web.zoom.us/j/81009647265?pwd=x</a>
        Meeting ID: 810 0964 7265 Passcode: EP2z6Z</p><p>Best,<br>Alex</p></div>`,
    }),
    // A time suggested in the text: the bar offers to schedule it.
    msg('work', PRIYA, 'Roadmap for January', 12, 'Can we go over the roadmap before the break? How about 1pm tomorrow?', {
      html: '<p>Hi Alex,</p><p>Can we go over the roadmap before the break? How about 1pm tomorrow?</p><p>Priya</p>',
    }),
    // The same in an email you sent (its recipients are invited).
    msg('work', ME, 'Print proofs', 14, 'How about 1pm tomorrow?', { to_addresses: `${JUN.name} <${JUN.address}>, ${ME.name} <${ME.address}>` }),
    // A reply to a time you suggested.
    msg('work', JUN, 'Re: Paper samples', 13, 'That works for me!'),
    // A calendar file (.ics) attached: the bar offers Add to calendar, the file Import.
    msg('work', { name: 'Typeface Week', address: 'tickets@typeface.example' }, 'Your ticket: Type & Layout workshop', 30,
      'Thanks for booking. The event is attached, add it to your calendar.', { has_attachments: true }),
  ];
  // ?pinthread: a pinned message with a newer reply in its conversation
  // (pinned first, as the backend sorts).
  if (params.has('pinthread')) {
    messages.unshift(msg('work', PRIYA, 'Studio move checklist', 60 * 30, 'Boxes arrive Monday; label yours by desk number.',
      { is_pinned: true, conversation_id: 'move', thread_count: 2 }));
    messages.splice(2, 0, msg('work', PRIYA, 'Re: Studio move checklist', 10, 'Movers moved to Tuesday. Same plan otherwise.',
      { is_read: false, conversation_id: 'move', thread_count: 2 }));
  }
  const takenOver = new Set();
  const body = m => m.html ?? `<div style="font-family: sans-serif"><p>${m.preview}</p><p>Thanks,<br>${m.from_name}</p></div>`;

  // ── Calendar ───────────────────────────────────────────────────────────
  let evId = 1;
  const ev = (cal, title, start, end, extra = {}) => ({
    id: evId++, account_id: 'work', calendar_id: cal, series_id: null, kind: 'single', title, location: '',
    start, end, all_day: false, time_zone: null, show_as: 'busy', sensitivity: 'normal', categories: [],
    organizer: ME, is_organizer: true, attendees: [], my_response: 'none', reminder_minutes: 15,
    online_url: null, is_cancelled: false, preview: '', has_attachments: false, ...extra,
  });
  const events = [];
  for (let w = -2; w < 6; w++) for (let i = 0; i < 5; i++) {
    const d = wd(w * 7 + i);
    events.push(ev('cal', 'Daily standup', at(d, 9, 30), at(d, 9, 45), {
      series_id: 'standup', kind: 'occurrence', online_url: 'https://teams.microsoft.com/l/meetup-join/demo',
      is_organizer: false, my_response: 'accepted', organizer: MINA,
      attendees: [
        { ...MINA, kind: 'required', response: 'accepted' },
        { ...JUN, kind: 'required', response: 'tentative' },
        { ...PRIYA, kind: 'optional', response: 'not_responded' },
        { name: 'Room 4', address: 'room4@kumostudio.example', kind: 'resource', response: 'none' },
      ],
      preview: 'Yesterday, today, blockers. Keep it to fifteen minutes.',
    }));
  }
  events.push(
    ev('cal', 'Lunch with Priya', at(wd(2), 12, 30), at(wd(2), 13, 30), { location: 'Bento & Co.' }),
    ev('cal', 'Brand workshop: Harbor & Pine', at(wd(2), 13), at(wd(2), 14, 30), {
      location: 'Harbor & Pine office, 4th floor', categories: ['Client'], is_organizer: false, my_response: 'accepted',
      organizer: DANA, preview: 'Agenda: mood boards, type pairings, and the logo shortlist. Bring the printed proofs.',
    }),
    ev('cal', 'Design review', at(wd(1), 14), at(wd(1), 15), { location: 'Studio 2', series_id: 'review', kind: 'occurrence' }),
    ev('cal', 'Focus time', at(wd(1), 9, 45), at(wd(1), 12), { reminder_minutes: null }),
    ev('cal', 'Print vendor sync', at(wd(3), 15), at(wd(3), 15, 30), { is_cancelled: true }),
    ev('cal', 'Sprint retro', at(wd(4), 16), at(wd(4), 17), { my_response: 'tentative', show_as: 'tentative', is_organizer: false, organizer: JUN }),
    ev('cal', 'Q1 budget', at(wd(3), 10), at(wd(3), 11), {
      my_response: 'not_responded', is_organizer: false, organizer: MINA, categories: ['Finance'], show_as: 'tentative',
      attendees: [{ ...MINA, kind: 'required', response: 'organizer' }, { ...ME, kind: 'required', response: 'not_responded' },
        { ...PRIYA, kind: 'optional', response: 'accepted' }],
    }),
    ev('cal', 'Harbor & Pine check-in', at(wd(3), 11), at(wd(3), 11, 30), { online_url: 'https://teams.microsoft.com/l/meetup-join/harbor' }),
    ev('cal', 'Late call with Tokyo', at(wd(3), 22, 30), at(wd(4), 0, 30)),
    ev('cal', 'Quarterly planning', floating(wd(7)), floating(wd(8)), { all_day: true, reminder_minutes: null }),
    ev('cal', 'Team offsite: Hakone', floating(wd(2)), floating(wd(5)), { all_day: true, show_as: 'away', location: 'Hakone', reminder_minutes: null }),
    ev('team', 'Jun: day off', floating(wd(4)), floating(wd(5)), { all_day: true, show_as: 'free', reminder_minutes: null, organizer: MINA }),
    ev('team', 'Release 2.4', floating(wd(10)), floating(wd(11)), { all_day: true, show_as: 'free', reminder_minutes: null, organizer: MINA }),
    ev('personal', 'Yoga', at(wd(2), 18, 30), at(wd(2), 19, 30), { show_as: 'free' }),
    ev('personal', 'Dentist', at(wd(1), 8), at(wd(1), 8, 45), { sensitivity: 'private' }),
  );
  // Zoho (CalDAV): calendar ids are collection paths.
  const ZMAIN = '/caldav/7c1e9a/events/';
  const ZFAMILY = '/caldav/5b20d4/events/';
  const zev = (cal, title, start, end, extra = {}) => ev(cal, title, start, end, { account_id: 'zoho', organizer: null, ...extra });
  events.push(
    zev(ZMAIN, 'Invoice run', at(wd(0), 16), at(wd(0), 16, 30), { reminder_minutes: 30 }),
    zev(ZMAIN, 'Studio photos', at(wd(4), 10), at(wd(4), 12), { location: 'Riverside studio' }),
    zev(ZFAMILY, 'Kai: football', at(wd(5), 9), at(wd(5), 10, 30), { show_as: 'free' }),
    zev(ZFAMILY, 'Grandma visiting', floating(wd(5)), floating(wd(7)), { all_day: true, show_as: 'free', reminder_minutes: null }),
  );
  events.push(
    ev('tcal', 'Client call (Teams)', at(wd(1), 11), at(wd(1), 11, 30), {
      account_id: 'teams', online_url: 'https://teams.microsoft.com/l/meetup-join/client',
      attendees: [{ ...KIM, kind: 'required', response: 'accepted' }], my_response: 'organizer',
    }),
    ev('tcal', 'Supplier sync', at(wd(3), 14), at(wd(3), 14, 45), {
      account_id: 'teams', online_url: 'https://teams.microsoft.com/l/meetup-join/supplier', organizer: DANA, is_organizer: false, my_response: 'accepted',
    }),
  );
  // The emailed invitation, as the email describes it.
  // A new event's fields (EventInput), as the backend makes them from an email or a file.
  const eventInput = (fields) => ({
    calendar_id: '', title: '', location: '', start: '', end: '', all_day: false, time_zone: null, show_as: 'busy',
    sensitivity: 'normal', categories: [], reminder_minutes: null, body_html: '', recurrence: null, attendees: null,
    online_meeting: null, ...fields,
  });
  const workshop = (fields = {}) => eventInput({
    title: 'Type & Layout workshop', location: 'Typeface Week, Hall B', start: at(wd(8), 9, 30), end: at(wd(8), 16, 30),
    body_html: '<p>Bring a laptop. Lunch is included.</p>', reminder_minutes: 60, ...fields,
  });
  /** What Add to calendar makes of the Zoom and ticket emails. */
  const fromEmail = m => {
    if (m?.subject === 'Zoom link') {
      const start = new Date(`${zoomTime.replace(' 10:00 AM', '')} 10:00`);
      return eventInput({
        title: 'Harbor & Pine kickoff', location: 'https://us05web.zoom.us/j/81009647265?pwd=x', start: iso(start),
        end: iso(new Date(start.getTime() + 3600_000)), body_html: `<div>${m.preview}</div>`,
      });
    }
    if (['Roadmap for January', 'Print proofs', 'Re: Paper samples'].includes(m?.subject)) {
      const d = new Date(Date.now());
      const start = new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1, 13);
      return eventInput({ title: m.subject.replace('Re: ', ''), start: iso(start), end: iso(new Date(start.getTime() + 1800_000)), body_html: m.html ?? `<div>${m.preview}</div>` });
    }
    return m?.subject.startsWith('Your ticket') ? workshop() : null;
  };
  const portfolio = () => ({
    ...ev('', 'Portfolio review', at(wd(4), 14), at(wd(4), 15), {
      account_id: 'zoho', organizer: KIM, is_organizer: false, my_response: 'not_responded', location: 'Atelier Laurent',
      attendees: [{ ...ZOHO, kind: 'required', response: 'not_responded' }, { name: 'Sam Ortiz', address: 'sam@atelier-laurent.example', kind: 'optional', response: 'accepted' }],
      preview: 'Let\u2019s walk through the new portfolio pieces.',
    }),
    id: 0,
  });
  const calendars = [
    { account_id: 'work', id: 'cal', name: 'Calendar', color: null, can_edit: true, is_default: true, owner: ME, online_meetings: true },
    { account_id: 'work', id: 'team', name: 'Kumo team', color: '#36a39d', can_edit: false, is_default: false, owner: MINA, online_meetings: false },
    { account_id: 'work', id: 'personal', name: 'Personal', color: '#d6679c', can_edit: true, is_default: false, owner: ME, online_meetings: false },
    { account_id: 'zoho', id: ZMAIN, name: 'My Calendar', color: '#8e6fd8', can_edit: true, is_default: true, owner: null, online_meetings: false },
    { account_id: 'zoho', id: ZFAMILY, name: 'Family', color: '#e3a03b', can_edit: true, is_default: false, owner: null, online_meetings: false },
    { account_id: 'teams', id: 'tcal', name: 'Calendar', color: null, can_edit: true, is_default: true, owner: ZOHO, online_meetings: true },
  ];
  const authError = params.has('autherror');

  // ── Preferences (Settings) ─────────────────────────────────────────────
  const general = {};
  if (params.has('rail')) general.modeSwitcher = 'rail';
  // Any general setting: ?g.tagStyle=chips&g.senderAvatars=true (JSON values, else strings).
  for (const [key, value] of params) {
    if (!key.startsWith('g.')) continue;
    try { general[key.slice(2)] = JSON.parse(value); } catch { general[key.slice(2)] = value; }
  }
  if (params.has('senders')) general.imageSenders = Array.from({ length: 40 }, (_, i) =>
    `${['news', 'billing', 'team', 'hello', 'updates'][i % 5]}@${['zeta', 'acme', 'kumo', 'orbit', 'maple', 'birch', 'lumen', 'atlas'][i % 8]}${i}.example`);
  const accountPrefs = params.has('senddelay') ? { work: { sendDelay: 10 } } : {};
  if (params.has('signature')) accountPrefs.work = { ...accountPrefs.work, signature: '<p>Alex Rivera<br>Kumo Studio</p>', signatureMode: 'new' };
  const prefs = Object.keys(general).length || Object.keys(accountPrefs).length
    ? { settings: { general, accounts: accountPrefs } } : {};

  // ── Outbox: queued messages go at their time, then show up in Sent ──────
  let outboxId = 1;
  const outbox = new Map();
  const sendLater = (item, message) => {
    const wait = Math.max(0, Date.parse(item.send_at) - Date.now());
    item.timer = setTimeout(() => {
      item.status = 'sending';
      const { timer, message: _, ...shown } = item;
      window.__emit({ type: 'outbox_changed', item: { ...shown } });
      setTimeout(() => {
        outbox.delete(item.id);
        // An address with "fail" in it: the server refuses it.
        if (message.to_address.includes('fail')) {
          window.__emit({ type: 'outbox_changed', item: { ...shown, status: 'failed', error: { kind: 'network', message: '554 5.7.1 Relay access denied' } } });
          return;
        }
        const original = messages.find(m => m.id === message.reply_to_id);
        messages.push(msg(message.account_id, ME, message.subject, 0, item.preview, {
          folder_id: 'sent', conversation_id: message.in_reply_to ? original?.conversation_id ?? null : null,
          to_addresses: message.to_address,
        }));
        window.__emit({ type: 'outbox_changed', item: { ...shown, status: 'sent' } });
        // The server's copy shows up a little later.
        setTimeout(() => window.__emit({ type: 'folder_changed', account_id: message.account_id, folder_id: 'sent', new_messages: 0 }), 1500);
      }, 700);
    }, wait);
  };

  const tagDefs = [{ name: 'Client', color: '#d4694e' }, { name: 'Finance', color: '#4f9a62' }, { name: 'Design', color: '#4f8ad6' }];

  const handlers = {
    get_all_prefs: () => prefs,
    send_message: ({ message }) => {
      const item = {
        id: `ob-${outboxId++}`, account_id: message.account_id, draft_id: message.draft_id, reply_to_id: message.reply_to_id,
        is_reply: !!message.in_reply_to, to_address: message.to_address, subject: message.subject,
        preview: message.body_text.replace(/\s+/g, ' ').trim().slice(0, 200),
        send_at: message.send_at ?? new Date().toISOString(), status: 'queued', error: null,
        scheduled: !!message.scheduled, on_server: false,
      };
      outbox.set(item.id, item);
      item.message = message;
      sendLater(item, message);
      // Outlook holds scheduled mail on its server.
      if (item.scheduled && accounts.find(a => a.id === message.account_id)?.provider === 'outlook') {
        setTimeout(() => {
          item.on_server = true;
          const { timer, message: _, ...shown } = item;
          window.__emit({ type: 'outbox_changed', item: shown });
        }, 600);
      }
      const { timer, message: _, ...shown } = item;
      return shown;
    },
    reschedule_send: ({ id, sendAt }) => {
      const item = outbox.get(id);
      if (!item || item.status !== 'queued') return null;
      clearTimeout(item.timer);
      Object.assign(item, { send_at: sendAt, on_server: false });
      sendLater(item, item.message);
      const { timer, message: _, ...shown } = item;
      return shown;
    },
    cancel_send: ({ id }) => {
      const item = outbox.get(id);
      if (!item || item.status !== 'queued') return false;
      clearTimeout(item.timer);
      outbox.delete(id);
      return true;
    },
    list_message_tags: () => messages.filter(m => m.tags.length).map(m => ({ message_id: m.id, tags: m.tags })),
    list_accounts: () => accounts,
    account_presets: () => [
      ['outlook', 'Outlook / Microsoft 365', 'microsoft', null],
      ['gmail', 'Gmail', 'password', 'Use an app password (needs 2-Step Verification on your Google account).'],
      ['zoho', 'Zoho Mail', 'password', 'Use an app-specific password if two-factor authentication is on.'],
      ['imap', 'Other (IMAP)', 'password', null],
    ].map(([provider, label, auth, help]) => ({ provider, label, config: { ...cfg, auth, calendar_url: null }, help, help_url: null })),
    get_sync_status: ({ accountId }) => ({ account_id: accountId, state: 'idle', folder_id: null, progress: null, error: null, last_synced_at: ago(2) }),
    get_sync_settings: ({ accountId }) => ({ account_id: accountId, sync_lookback: '3_months', sync_mode: '30_min' }),
    list_folders: () => folders,
    list_tag_definitions: () => tagDefs,
    list_messages: ({ accountId, folderId }) => messages.filter(m => m.account_id === accountId && m.folder_id === folderId),
    list_unified_messages: ({ folders: refs }) =>
      messages.filter(m => refs.some(r => r.account_id === m.account_id && r.folder_id === m.folder_id)),
    list_conversation: ({ accountId, conversationId }) => messages
      .filter(m => m.account_id === accountId && m.conversation_id === conversationId && m.folder_id !== 'drafts')
      .sort((a, b) => b.date.localeCompare(a.date)),
    list_conversation_drafts: ({ accountId, conversationId }) => messages
      .filter(m => m.account_id === accountId && m.conversation_id === conversationId && m.folder_id === 'drafts' && !takenOver.has(m.id))
      .sort((a, b) => b.date.localeCompare(a.date)),
    // A draft from Drafts continued here: a local draft standing for it.
    edit_server_draft: ({ messageId }) => {
      const m = messages.find(x => x.id === messageId);
      takenOver.add(m.id);
      return {
        id: `server-${m.id}`, account_id: m.account_id, reply_to_id: null, folder_id: null,
        to_address: m.to_addresses, cc_address: m.cc_addresses, bcc_address: '', subject: m.subject,
        body_html: body(m), body_text: m.preview, in_reply_to: m.conversation_id ? '<retro-2@kumo.example>' : null, is_html_capable: true,
        attachments: [], closed: false, created_at: m.date, updated_at: m.date,
      };
    },
    // Deleting a draft moves its server copy to Deleted Items; Undo saves it again.
    trash_draft: ({ accountId, id }) => ({ account_id: accountId, draft_id: id, trash_folder_id: 'trash', remote_id: null }),
    restore_draft: ({ draft }) => ({
      ...draft, attachments: [], closed: false, created_at: new Date().toISOString(), updated_at: new Date().toISOString(),
    }),
    // Files dropped from the file manager (Linux: Tauri reports the paths).
    attach_dropped_files: ({ draftId }) => ({
      added: [{ id: `att-${Date.now()}`, draft_id: draftId, name: 'report.docx', content_type: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document', size: 18432 }],
      skipped: [],
    }),
    // Files attached to a draft (picked, pasted or dropped).
    add_draft_attachment: ({ draftId, name, contentType, dataBase64 }) => ({
      id: `att-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`, draft_id: draftId, name,
      content_type: contentType, size: Math.floor((dataBase64?.length ?? 0) * 3 / 4),
    }),
    get_message_body: ({ messageId }) => { const m = messages.find(x => x.id === messageId); return { html: m ? body(m) : '', text: m?.preview ?? '' }; },
    get_message_images: () => ({}),
    get_reply_quote: ({ messageId }) => {
      const m = messages.find(x => x.id === messageId);
      return m ? `<hr><div><b>From:</b> ${m.from_name} &lt;${m.from_address}&gt;<br><b>Sent:</b> ${new Date(m.date).toLocaleString()}<br><b>Subject:</b> ${m.subject}</div><div>${body(m)}</div>` : '';
    },
    window_support: () => ({ tray: true, minimize_events: true }),
    list_calendars: () => (authError ? [] : calendars),
    list_calendar_events: ({ from, to }) => events.filter(e => e.start < to && e.end > from),
    get_event_details: ({ eventId }) => {
      const e = events.find(x => x.id === eventId);
      const weekly = { frequency: 'weekly', interval: 1, days_of_week: ['monday', 'tuesday', 'wednesday', 'thursday', 'friday'],
        day_of_month: null, week_of_month: null, month: null, until: null, count: null };
      return {
        body_html: e?.preview ? `<p>${e.preview}</p>` : '',
        recurrence: e?.series_id === 'standup' ? weekly
          : e?.series_id === 'review' ? { ...weekly, days_of_week: ['tuesday'] } : null,
        series_start: e?.series_id ? e.start : null,
        series_end: e?.series_id ? e.end : null,
      };
    },
    // Edits change the mock's events (dates as sent: all-day ones are YYYY-MM-DD).
    create_event: ({ accountId, input }) => {
      const day = s => (s.length === 10 ? `${s}T00:00:00Z` : s);
      const e = ev(input.calendar_id, input.title, day(input.start), day(input.end), {
        account_id: accountId, all_day: input.all_day, location: input.location, show_as: input.show_as,
        sensitivity: input.sensitivity, categories: input.categories, reminder_minutes: input.reminder_minutes,
        attendees: (input.attendees ?? []).map(a => ({ ...a, response: 'none' })),
        my_response: input.attendees?.length ? 'organizer' : 'none',
        online_url: input.online_meeting ? 'https://teams.microsoft.com/l/meetup-join/new' : null,
      });
      events.push(e);
      setTimeout(() => window.__emit({ type: 'calendar_changed', account_id: accountId }), 50);
      return e;
    },
    update_event: ({ eventId, input }) => {
      const e = events.find(x => x.id === eventId);
      const day = s => (s.length === 10 ? `${s}T00:00:00Z` : s);
      if (e) Object.assign(e, {
        calendar_id: input.calendar_id, title: input.title, location: input.location, start: day(input.start),
        end: day(input.end), all_day: input.all_day, show_as: input.show_as, sensitivity: input.sensitivity,
        categories: input.categories, reminder_minutes: input.reminder_minutes,
      });
      return null;
    },
    respond_to_event: ({ eventId, rsvp }) => {
      const e = events.find(x => x.id === eventId);
      if (!e) return null;
      if (rsvp.response === 'decline') events.splice(events.indexOf(e), 1);
      else Object.assign(e, { my_response: rsvp.response === 'accept' ? 'accepted' : 'tentative', show_as: rsvp.response === 'accept' ? 'busy' : 'tentative' });
      return null;
    },
    get_free_busy: ({ addresses, start, end }) => addresses.map(address => ({
      address,
      error: address.endsWith('.example') || address.includes('@') ? null : 'No free/busy information',
      busy: events.filter(e => !e.all_day && e.start < end && e.end > start && e.show_as !== 'free'
        && (address === ME.address || e.organizer?.address === address || e.attendees.some(a => a.address === address)))
        .map(e => ({ start: e.start, end: e.end, status: e.show_as === 'tentative' ? 'tentative' : 'busy' })),
    })),
    // Search: a small stand-in for crates/core/src/search.rs (words, from:,
    // to:, subject:, has:attachment, is:unread; close matches for from:).
    search_mail: ({ request }) => {
      const terms = [...request.text.matchAll(/(\w+):("[^"]*"|\S+)|("[^"]*")|(\S+)/g)].map(m => ({
        key: m[1]?.toLowerCase() ?? null, value: (m[2] ?? m[3] ?? m[4] ?? '').replace(/"/g, '').toLowerCase(),
      }));
      const inScope = m => request.account_ids.includes(m.account_id)
        && (!request.folder || (m.account_id === request.folder.account_id && m.folder_id === request.folder.folder_id))
        && (!request.attachments_only || m.has_attachments);
      const text = m => `${m.subject} ${m.from_name} ${m.from_address} ${m.preview}`.toLowerCase();
      const test = (m, t, loose) => {
        const v = t.value;
        switch (t.key) {
          case null: return text(m).includes(v);
          case 'from': return loose ? `${m.from_address} ${m.to_addresses} ${m.preview}`.toLowerCase().includes(v.split('@')[0])
            : v.includes('@') && v.includes('.') ? m.from_address.toLowerCase() === v : `${m.from_name} ${m.from_address}`.toLowerCase().includes(v);
          case 'to': return m.to_addresses.toLowerCase().includes(v);
          case 'subject': return m.subject.toLowerCase().includes(v);
          case 'has': return m.has_attachments;
          case 'is': return v === 'unread' ? !m.is_read : v === 'flagged' ? m.is_flagged : true;
          default: return text(m).includes(v);
        }
      };
      const found = messages.filter(m => inScope(m) && terms.every(t => test(m, t, false)));
      const related = terms.some(t => t.key === 'from')
        ? messages.filter(m => inScope(m) && !found.includes(m) && terms.every(t => test(m, t, true))) : [];
      const highlight = terms.filter(t => t.value.length > 1 && !['has', 'is'].includes(t.key)).map(t => t.value);
      const hits = [...found, ...related].flatMap(m => {
        if (request.attachments_only) return [{ message_id: m.id, kind: 'attachment', text: '', attachments: m.id % 2 ? ['Logo directions.pdf', 'proofs.zip'] : [] }];
        const to = terms.find(t => t.key === 'to');
        return to ? [{ message_id: m.id, kind: 'to', text: m.to_addresses, attachments: [] }] : [];
      });
      return { messages: found, related, hits, highlight, warnings: [] };
    },
    search_people: ({ text }) => {
      const words = text.toLowerCase().replace(/\w+:/g, '').split(/\s+/).filter(Boolean);
      const seen = new Map();
      for (const m of messages) {
        const key = m.from_address.toLowerCase();
        if (!words.every(w => `${m.from_name} ${key}`.toLowerCase().includes(w))) continue;
        const p = seen.get(key) ?? { name: m.from_name, address: m.from_address, count: 0 };
        p.count++;
        seen.set(key, p);
      }
      return [...seen.values()].sort((a, b) => b.count - a.count);
    },
    search_events: ({ accountIds, text }) => {
      const words = text.toLowerCase().replace(/\w+:/g, '').split(/\s+/).filter(Boolean);
      return events.filter(e => (!accountIds.length || accountIds.includes(e.account_id))
        && words.every(w => `${e.title} ${e.location}`.toLowerCase().includes(w)));
    },
    suggest_people: ({ query }) => [MINA, JUN, PRIYA, DANA, { name: 'Lena Fischer', address: 'lena@kumostudio.example' }]
      .filter(p => (p.name + p.address).toLowerCase().includes(query.toLowerCase())),
    get_meeting_invite: ({ messageId }) => {
      const m = messages.find(x => x.id === messageId);
      // Meeting details in the text, or a calendar file: found again once added.
      const toAdd = fromEmail(m);
      if (toAdd) {
        const added = events.find(e => e.title === toAdd.title && Date.parse(e.start) === Date.parse(toAdd.start));
        const event = added ?? { ...ev('', toAdd.title, toAdd.start, toAdd.end), id: 0, online_url: toAdd.location || null };
        return { kind: 'request', event, series: false, in_calendar: !!added, source: { 'Zoom link': 'text', 'Roadmap for January': 'suggested', 'Print proofs': 'suggested', 'Re: Paper samples': 'answered' }[m.subject] ?? 'file',
          service: m.subject === 'Zoom link' ? 'Zoom' : null };
      }
      if (!m?.subject.startsWith('Invitation:')) return null;
      if (m.account_id === 'zoho') {
        const added = events.find(e => e.account_id === 'zoho' && e.title === 'Portfolio review');
        return { kind: 'request', event: added ?? portfolio(), series: false, in_calendar: !!added, source: 'email', service: null };
      }
      const e = events.find(x => x.title === 'Q1 budget') ?? null;
      return { kind: 'request', event: e, series: false, in_calendar: !!e, source: 'server', service: null };
    },
    event_from_message: ({ messageId }) => {
      const m = messages.find(x => x.id === messageId);
      return fromEmail(m) ?? eventInput({ title: m.subject.replace(/^(re|fw|fwd):\s*/i, ''), body_html: `<div>${m.preview}</div>` });
    },
    list_message_attachments: ({ messageId }) => {
      const m = messages.find(x => x.id === messageId);
      return m?.subject.startsWith('Your ticket') ? [{ id: 'a1', name: 'workshop.ics', content_type: 'text/calendar', size: 1210 }] : [];
    },
    read_attachment_calendar: () => [workshop(), workshop({ title: 'Type & Layout: day 2', start: at(wd(9), 9, 30), end: at(wd(9), 16, 30) })],
    read_calendar_file: () => [
      eventInput({ title: 'Holiday: New Year', start: '2027-01-01', end: '2027-01-02', all_day: true, show_as: 'free', reminder_minutes: null }),
      eventInput({ title: 'Conference keynote', start: at(wd(10), 9), end: at(wd(10), 10) }),
      eventInput({ title: 'Book club', start: at(wd(3), 19), end: at(wd(3), 20, 30),
        recurrence: { frequency: 'monthly', interval: 1, days_of_week: [], day_of_month: null, week_of_month: null, month: null, until: null, count: null } }),
    ],
    import_events: ({ accountId, calendarId, events: list }) => {
      let added = 0, skipped = 0;
      for (const input of list) {
        const day = x => (x.length === 10 ? `${x}T00:00:00Z` : x);
        if (events.some(e => e.calendar_id === calendarId && e.title === input.title && e.start === day(input.start))) { skipped++; continue; }
        events.push(ev(calendarId, input.title, day(input.start), day(input.end), { account_id: accountId, all_day: input.all_day, location: input.location }));
        added++;
      }
      setTimeout(() => window.__emit({ type: 'calendar_changed', account_id: accountId }), 50);
      return { added, skipped, failed: [] };
    },
    respond_to_invite: ({ rsvp }) => {
      if (rsvp.response !== 'decline') {
        const e = { ...portfolio(), id: evId++, calendar_id: ZMAIN, my_response: rsvp.response === 'accept' ? 'accepted' : 'tentative' };
        events.push(e);
        setTimeout(() => window.__emit({ type: 'calendar_changed', account_id: 'zoho' }), 50);
      }
      return null;
    },
    set_account_options: ({ accountId, options }) => {
      const a = accounts.find(x => x.id === accountId);
      Object.assign(a, options);
      for (let i = calendars.length - 1; i >= 0; i--) if (!a.use_calendar && calendars[i].account_id === accountId) calendars.splice(i, 1);
      return a;
    },
    set_calendar_url: ({ accountId, url }) => {
      const a = accounts.find(x => x.id === accountId);
      if (a) a.config.calendar_url = url;
      return null;
    },
    delete_event: ({ eventId, scope }) => {
      const e = events.find(x => x.id === eventId);
      for (let i = events.length - 1; i >= 0; i--) {
        const x = events[i];
        if (x.id === eventId || (scope === 'series' && e?.series_id && x.series_id === e.series_id)) events.splice(i, 1);
      }
      return null;
    },
    get_calendar_statuses: () => [{
      account_id: 'work', syncing: false, last_synced_at: ago(1),
      error: authError ? { kind: 'auth', message: 'Access is denied. (Sign in again to grant Tokushi access.)' } : null,
    }, {
      account_id: 'zoho', syncing: false, last_synced_at: ago(3),
      error: authError ? { kind: 'auth', message: "calendar.zoho.com didn't accept the password for its calendars" } : null,
    }, { account_id: 'teams', syncing: false, last_synced_at: ago(2), error: null }],
    create_calendar: ({ accountId, name }) => {
      const c = { account_id: accountId, id: `cal-${nextId++}`, name, color: null, can_edit: true, is_default: false, owner: ME };
      calendars.push(c);
      return c;
    },
    rename_calendar: ({ calendarId, name }) => { const c = calendars.find(x => x.id === calendarId); if (c) c.name = name; return null; },
    delete_calendar: ({ calendarId }) => {
      calendars.splice(calendars.findIndex(x => x.id === calendarId), 1);
      return null;
    },
    'plugin:event|listen': ({ event, handler }) => { listeners.push({ event, handler }); return nextId++; },

    // ── Translation (engine faked below) ──
    detect_language: ({ text }) => {
      const french = (text.match(/\b(le|la|les|nous|vous|pour|merci|votre|avec|pourriez)\b/gi) ?? []).length;
      return french >= 3 ? 'fr' : text.length > 40 ? 'en' : null;
    },
    prepare_translation: async ({ from, to }) => {
      const pairs = from === 'en' || to === 'en' ? [[from, to]] : [[from, 'en'], ['en', to]];
      const missing = pairs.filter(([f, t]) => !downloadedPairs.has(`${f}-${t}`));
      if (missing.length) {
        const total = 31_000_000 * missing.length;
        for (let done = 0; done <= total; done += total / 10) {
          window.__emit({ type: 'translation_download', done, total });
          await new Promise(r => setTimeout(r, 100));
        }
        missing.forEach(([f, t]) => downloadedPairs.add(`${f}-${t}`));
      }
      return {
        engine: 'engine/bergamot-translator-4.0.wasm',
        models: pairs.map(([f, t]) => ({ from: f, to: t, model: `models/${f}-${t}/model.bin`, lex: null, vocab: [`models/${f}-${t}/vocab.spm`], precision: 'int8shiftAlphaAll' })),
      };
    },
    list_translation_languages: () => {
      const langs = new Map();
      for (const pair of downloadedPairs) {
        const lang = pair.split('-').find(c => c !== 'en');
        langs.set(lang, (langs.get(lang) ?? 0) + 27_000_000);
      }
      return [...langs].map(([language, bytes]) => ({ language, bytes }));
    },
    // A few misspellings, for the editor's right-click menu.
    check_spelling: ({ word }) => ({ teh: ['the', 'tea', 'ten'], recieve: ['receive', 'relieve'], tomorow: ['tomorrow'], zxqv: [] })[word.toLowerCase()] ?? null,
    delete_translation_language: ({ language }) => {
      for (const pair of [...downloadedPairs]) if (!language || pair.split('-').includes(language)) downloadedPairs.delete(pair);
      return null;
    },
  };
  const downloadedPairs = new Set();

  // The translation worker, faked: a phrasebook for the French email,
  // anything else marked as translated.
  const PHRASES = [
    ['Bonjour Alex,', 'Hello Alex,'],
    ['Merci pour votre message. Vous trouverez ci-joint le devis pour le stand du salon de Lyon.', 'Thank you for your message. Please find attached the quote for the stand at the Lyon fair.'],
    ['Nous pouvons livrer les panneaux <b>le 14 mars</b> au plus tard. Pourriez-vous nous confirmer les dimensions avant vendredi ?', 'We can deliver the panels by <b>March 14</b> at the latest. Could you confirm the dimensions before Friday?'],
    ['Bien cordialement,', 'Kind regards,'],
  ];
  const RealWorker = window.Worker;
  window.Worker = class extends EventTarget {
    constructor(url, opts) {
      if (!String(url).includes('bergamot/worker.js')) return new RealWorker(url, opts);
      super();
      this.onmessage = null;
      this.onerror = null;
    }
    postMessage({ id, op, texts }) {
      const reply = (data) => setTimeout(() => this.onmessage?.({ data }), 50);
      if (op === 'translate') {
        texts.forEach((_, i) => setTimeout(() => this.onmessage?.({ data: { id, progress: { done: i + 1, total: texts.length } } }), 150 * (i + 1)));
        const out = texts.map(t => PHRASES.reduce((acc, [fr, en]) => acc.replace(fr, en), t));
        setTimeout(() => reply({ id, ok: true, result: out }), 150 * (texts.length + 1));
      } else reply({ id, ok: true, result: op === 'load' ? ['fr-en'] : true });
    }
    terminate() {}
  };
  const listeners = [];
  // Any Tauri event by name, e.g. a file drop from the file manager (Linux):
  //   __emitTauri('tauri://drag-drop', { paths: ['/home/a/report.docx'], position: { x: 10, y: 10 } })
  window.__emitTauri = (event, payload) => {
    for (const l of listeners.filter(l => l.event === event)) callbacks.get(l.handler)?.({ event, id: 0, payload });
  };
  window.__emit = (payload) => {
    for (const l of listeners.filter(l => l.event === 'core://event')) callbacks.get(l.handler)?.({ event: l.event, id: 0, payload });
  };

  window.__calls = [];
  window.__TAURI_INTERNALS__ = {
    invoke: async (cmd, args) => {
      window.__calls.push(cmd);
      const h = handlers[cmd];
      if (h) return h(args || {});
      if (cmd.startsWith('list_') || cmd.startsWith('load_')) return [];
      return null;
    },
    transformCallback: (cb) => { const i = nextId++; callbacks.set(i, cb); return i; },
    unregisterCallback: (i) => callbacks.delete(i),
    convertFileSrc: (s, protocol) => protocol === 'tokushi-translations' ? 'data:application/octet-stream;base64,AA==' : s,
    metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
})();
