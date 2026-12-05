//! The demo's people, folders and mail.  Everything is fictional; addresses
//! use the reserved `.example` domain.

use std::collections::HashMap;

use base64::Engine;
use chrono::{Duration, Local, NaiveTime, SecondsFormat, TimeZone, Utc};
use tokushi_core::account::ProviderKind;
use tokushi_core::provider::RemoteMessage;
use tokushi_core::types::{Flags, Folder, TagDefinition};

use crate::{art, DemoFile, Msg};

pub struct DemoAccount {
    pub id:    &'static str,
    pub email: &'static str,
    pub name:  &'static str,
    pub kind:  ProviderKind,
}

pub const ACCOUNTS: &[DemoAccount] = &[
    DemoAccount { id: "demo-work", email: "alex@kumostudio.example", name: "Alex Rivera", kind: ProviderKind::Outlook },
    DemoAccount { id: "demo-home", email: "alex@hoshi.example", name: "Alex Rivera", kind: ProviderKind::Gmail },
];

pub(crate) struct MailboxData {
    pub folders:  Vec<Folder>,
    pub messages: Vec<(&'static str, Msg)>,
}

pub(crate) fn tag_definitions() -> Vec<TagDefinition> {
    [("Design", "#5ca9e5"), ("Client", "#e8825d"), ("Finance", "#4ca64c"), ("Internal", "#a589cb")]
        .into_iter()
        .map(|(name, color)| TagDefinition { name: name.into(), color: Some(color.into()) })
        .collect()
}

pub(crate) fn mailbox(account_id: &str) -> MailboxData {
    match account_id {
        "demo-work" => work(),
        "demo-home" => home(),
        // An account added while in the demo: an empty mailbox.
        _ => MailboxData { folders: standard_folders(&[]), messages: Vec::new() },
    }
}

// ── Building blocks ──────────────────────────────────────────────────────────

fn folder(id: &str, name: &str, special: Option<&str>) -> Folder {
    Folder {
        id:           id.into(),
        name:         name.into(),
        delimiter:    Some("/".into()),
        special_use:  special.map(Into::into),
        ..Default::default()
    }
}

fn standard_folders(extra: &[(&str, &str)]) -> Vec<Folder> {
    let mut folders = vec![
        folder("inbox", "Inbox", Some("Inbox")),
        folder("drafts", "Drafts", Some("Drafts")),
        folder("sent", "Sent", Some("Sent")),
        folder("archive", "Archive", Some("Archive")),
        folder("junk", "Junk", Some("Junk")),
        folder("trash", "Trash", Some("Trash")),
    ];
    folders.extend(extra.iter().map(|(id, name)| folder(id, name, None)));
    folders
}

fn utc(dt: chrono::DateTime<Local>) -> String {
    dt.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Secs, false)
}

/// `minutes` before now.
fn ago(minutes: i64) -> String {
    utc(Local::now() - Duration::minutes(minutes))
}

/// `days` ago at a local time of day.
fn day(days: i64, hour: u32, minute: u32) -> String {
    let date = Local::now().date_naive() - Duration::days(days);
    let time = NaiveTime::from_hms_opt(hour, minute, 0).expect("valid time");
    utc(Local.from_local_datetime(&date.and_time(time)).earliest().expect("local time exists"))
}

/// Plain text for the list preview.
pub(crate) fn preview(html: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                text.push(' ');
            }
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text.replace("&amp;", "&").replace("&nbsp;", " ").replace("&rsquo;", "’").replace("&mdash;", "—");
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

fn html(body: &str) -> String {
    format!(
        r#"<div style="font-family: -apple-system, 'Segoe UI', Ubuntu, sans-serif; font-size: 14px; line-height: 1.6; color: #222">{body}</div>"#
    )
}

struct B {
    folder: &'static str,
    msg:    Msg,
}

fn mail(folder: &'static str, id: &str, from: (&str, &str), subject: &str, date: String, body: &str) -> B {
    let html = html(body);
    B {
        folder,
        msg: Msg {
            meta: RemoteMessage {
                remote_id:           id.into(),
                subject:             subject.into(),
                from_name:           from.0.into(),
                from_address:        from.1.into(),
                date,
                flags:               Flags { read: true, ..Default::default() },
                has_attachments:     false,
                preview:             preview(&html),
                internet_message_id: Some(format!("<{id}@demo.example>")),
                categories:          None,
                conversation_id:     None,
                to:                  None,
                cc:                  None,
            },
            html,
            files: Vec::new(),
            inline: HashMap::new(),
        },
    }
}

impl B {
    fn unread(mut self) -> Self {
        self.msg.meta.flags.read = false;
        self
    }
    fn flagged(mut self) -> Self {
        self.msg.meta.flags.flagged = true;
        self
    }
    fn pinned(mut self) -> Self {
        self.msg.meta.flags.pinned = true;
        self
    }
    fn tags(mut self, tags: &[&str]) -> Self {
        self.msg.meta.categories = Some(tags.iter().map(|t| t.to_string()).collect());
        self
    }
    fn thread(mut self, id: &str) -> Self {
        self.msg.meta.conversation_id = Some(id.into());
        self
    }
    fn to(mut self, to: &str) -> Self {
        self.msg.meta.to = Some(to.into());
        self
    }
    fn file(mut self, name: &str, content_type: &str, data: Vec<u8>) -> Self {
        self.msg.files.push(DemoFile { name: name.into(), content_type: content_type.into(), data });
        self.msg.meta.has_attachments = true;
        self
    }
    /// An inline image the body shows as `cid:<cid>`.
    fn image(mut self, cid: &str, svg: String) -> Self {
        let data = base64::engine::general_purpose::STANDARD.encode(svg);
        self.msg.inline.insert(cid.into(), format!("data:image/svg+xml;base64,{data}"));
        self
    }
    fn done(self) -> (&'static str, Msg) {
        (self.folder, self.msg)
    }
}

/// An image to attach (the app's icon).
fn image() -> Vec<u8> {
    include_bytes!("../../../src-tauri/icons/256x256.png").to_vec()
}

fn text(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

// ── People ───────────────────────────────────────────────────────────────────

const ME_WORK: &str = "Alex Rivera <alex@kumostudio.example>";
const ME_HOME: &str = "Alex Rivera <alex@hoshi.example>";

const MINA: (&str, &str) = ("Mina Sato", "mina@kumostudio.example");
const THEO: (&str, &str) = ("Theo Lindqvist", "theo@kumostudio.example");
const PRIYA: (&str, &str) = ("Priya Raman", "priya@kumostudio.example");
const JONAS: (&str, &str) = ("Jonas Weber", "jonas@kumostudio.example");
const LENA: (&str, &str) = ("Lena Okafor", "lena@kumostudio.example");
const AIKO: (&str, &str) = ("Aiko Tanaka", "aiko@kumostudio.example");
const RAFAEL: (&str, &str) = ("Rafael Costa", "rafael@kumostudio.example");
const SAM: (&str, &str) = ("Sam Okoye", "sam@fernhilltea.example");
const ALEX_WORK: (&str, &str) = ("Alex Rivera", "alex@kumostudio.example");
const ALEX_HOME: (&str, &str) = ("Alex Rivera", "alex@hoshi.example");

// ── Work: a small design studio ──────────────────────────────────────────────

fn work() -> MailboxData {
    let folders = standard_folders(&[("clients", "Clients"), ("receipts", "Receipts")]);
    let messages = vec![
        mail("inbox", "w1", MINA, "Homepage redesign: round two", ago(25), r#"
<p>Hi Alex,</p>
<p>Round two of the homepage is attached. The hero now leads with the seasonal collection, and the navigation drops to four items. I also tried a warmer background on the story section.</p>
<p>Could you take a look before the 2 o&rsquo;clock review? I&rsquo;d love a gut reaction on the type size in the hero.</p>
<p>Thanks!<br>Mina</p>"#)
            .unread().tags(&["Design"]).to(ME_WORK).file("homepage-round-two.png", "image/png", image()).done(),

        mail("inbox", "w16", MINA, "Invitation: Q1 budget", ago(40), r#"
<p>Hi Alex,</p>
<p>Let&rsquo;s go through the Q1 budget together before it goes to the partners. I&rsquo;ve put an hour in next week; tell me if the time doesn&rsquo;t work.</p>
<p>Mina</p>"#)
            .unread().to(ME_WORK).done(),

        mail("inbox", "w2", THEO, "Re: Friday planning", ago(70), r#"
<p>Works for me. Let&rsquo;s keep Friday morning for the client walkthrough and move the team lunch to 12:30.</p>
<p>I&rsquo;ll book the big room and send the invite.</p>
<p>Theo</p>
<blockquote style="border-left: 3px solid #ccc; margin: 12px 0; padding-left: 12px; color: #555">
<p>Can we fit the walkthrough and lunch into Friday? Morning is best for the client.</p>
</blockquote>"#)
            .unread().thread("w-friday").to(ME_WORK).done(),

        mail("inbox", "w3", ("Studio Calendar", "calendar@kumostudio.example"), "Reminder: Design review at 2:00 PM", ago(130), r#"
<p><strong>Design review</strong><br>Today, 2:00 – 3:00 PM · Big room</p>
<p>Agenda: homepage round two, label concepts, next week&rsquo;s schedule.</p>"#)
            .tags(&["Internal"]).to(ME_WORK).done(),

        mail("inbox", "w4", PRIYA, "Spring campaign budget", ago(190), r#"
<p>Hi Alex,</p>
<p>Here&rsquo;s the first pass at the spring campaign budget. Photography is the biggest line; I&rsquo;ve kept a 10% buffer for reshoots.</p>
<p>Can you confirm the print run by Thursday? Then I can lock in the quote.</p>
<p>Priya</p>"#)
            .flagged().tags(&["Finance"]).to(ME_WORK)
            .file("spring-budget.csv", "text/csv", text("Item,Amount\nPhotography,4200\nPrint,2600\nIllustration,1800\nBuffer,860\nTotal,9460\n"))
            .done(),

        mail("inbox", "w5", JONAS, "Fernhill Tea: feedback on the label concepts", day(1, 16, 20), r#"
<p>Hi all,</p>
<p>Fernhill loved concept B. A few notes from the call:</p>
<ul>
<li>Keep the hand-drawn leaf, but simplify it for the small tins.</li>
<li>They&rsquo;d like to see the green a shade darker.</li>
<li>The tasting notes should move to the back.</li>
</ul>
<table cellpadding="0" cellspacing="0" style="margin: 16px 0"><tr>
<td style="padding-right: 12px; text-align: center; font-size: 12px; color: #666"><img src="cid:concept-a" width="150" height="190" alt="Concept A" style="border-radius: 6px"><br>A · Meadow</td>
<td style="padding-right: 12px; text-align: center; font-size: 12px; color: #2f5d50"><img src="cid:concept-b" width="150" height="190" alt="Concept B" style="border-radius: 6px; outline: 2px solid #2f5d50; outline-offset: 2px"><br><strong>B · Evergreen (chosen)</strong></td>
<td style="text-align: center; font-size: 12px; color: #666"><img src="cid:concept-c" width="150" height="190" alt="Concept C" style="border-radius: 6px"><br>C · Dusk</td>
</tr></table>
<p>Next check-in is Tuesday.</p>
<p>Jonas</p>"#)
            .tags(&["Client"]).to(ME_WORK)
            .image("concept-a", art::tin("#e9dcc3", "#7a8f5a", "#c8d6a6", "MEADOW"))
            .image("concept-b", art::tin("#2f5d50", "#f4efe6", "#3e7363", "EVERGREEN"))
            .image("concept-c", art::tin("#3d3f6b", "#e8d9c4", "#9a8fc9", "DUSK"))
            .done(),

        mail("inbox", "w6", LENA, "Staging site is live", day(1, 11, 5), r#"
<p>The staging site is up with the new product pages. Image loading is much faster now that the gallery is lazy-loaded.</p>
<p>Known issue: the newsletter form doesn&rsquo;t submit yet. Fix coming tomorrow.</p>
<p>Lena</p>"#)
            .to(ME_WORK).done(),

        mail("inbox", "w7", ("People Team", "people@kumostudio.example"), "Holiday schedule for December", day(3, 9, 0), r#"
<p>Hello everyone,</p>
<p>The studio closes from December 24 and reopens on January 2. Please add your time off to the shared calendar by the end of next week.</p>
<p>Happy planning!</p>"#)
            .pinned().tags(&["Internal"]).to(ME_WORK).done(),

        mail("inbox", "w8", RAFAEL, "Photos from the offsite", day(3, 17, 45), r#"
<p>Hey Alex,</p>
<p>The contact sheet from the offsite is attached. Full-resolution files are in the shared drive under <em>Offsite / Selects</em>.</p>
<p>Rafael</p>"#)
            .to(ME_WORK).file("offsite-contact-sheet.png", "image/png", image()).done(),

        mail("inbox", "w9", ("The Weekly Sketch", "hello@weeklysketch.example"), "Issue 48: Grids that breathe", day(4, 7, 30), r#"
<div style="max-width: 560px; margin: 0 auto">
  <div style="background: #2f5d50; color: #f4efe6; padding: 28px 24px; border-radius: 8px 8px 0 0">
    <div style="font-size: 12px; letter-spacing: 0.12em; text-transform: uppercase; opacity: 0.8">The Weekly Sketch · Issue 48</div>
    <div style="font-size: 26px; font-weight: 600; margin-top: 6px">Grids that breathe</div>
  </div>
  <img src="cid:sketch-hero" width="560" height="200" alt="" style="display: block; width: 100%; height: auto">
  <div style="background: #faf7f2; padding: 20px 24px; border-radius: 0 0 8px 8px">
    <p>This week: why generous margins make dense layouts easier to read, three ways to break a grid on purpose, and a reader&rsquo;s question about pairing a serif with a mono.</p>
    <p><strong>1. Margins first.</strong> Set the outer margins before the columns, and the columns stop fighting for space.</p>
    <p><strong>2. Break it on purpose.</strong> One element off the grid draws the eye. Two looks like a mistake.</p>
    <p><strong>3. Reader question.</strong> A mono pairs best with a serif that has a similar x-height.</p>
  </div>
</div>"#)
            .unread().to(ME_WORK).image("sketch-hero", art::grid()).done(),

        mail("inbox", "w15", ("Studio Ops", "ops@kumostudio.example"), "November studio report", day(2, 8, 30), r#"
<div style="max-width: 560px">
  <p style="font-size: 18px; font-weight: 600; margin: 0 0 4px">November at a glance</p>
  <p style="margin: 0 0 16px; color: #666">Busiest month of the year so far, and every deadline met.</p>
  <table cellpadding="0" cellspacing="0" width="100%" style="margin-bottom: 18px"><tr>
    <td style="background: #eef4f1; border-radius: 8px; padding: 12px 14px; width: 33%"><div style="font-size: 22px; font-weight: 600; color: #2f5d50">71</div><div style="font-size: 12px; color: #666">deliverables shipped</div></td>
    <td style="width: 10px"></td>
    <td style="background: #fdf3e7; border-radius: 8px; padding: 12px 14px; width: 33%"><div style="font-size: 22px; font-weight: 600; color: #b9702e">4</div><div style="font-size: 12px; color: #666">new clients</div></td>
    <td style="width: 10px"></td>
    <td style="background: #eef1f8; border-radius: 8px; padding: 12px 14px; width: 33%"><div style="font-size: 22px; font-weight: 600; color: #3d5a80">98%</div><div style="font-size: 12px; color: #666">on time</div></td>
  </tr></table>
  <p style="font-weight: 600; margin: 0 0 8px">Deliverables per month</p>
  <img src="cid:report-chart" width="520" height="210" alt="Bar chart of deliverables per month, rising to 71 in November" style="max-width: 100%; height: auto; border: 1px solid #e6e8ea; border-radius: 8px">
  <p style="color: #666; font-size: 13px">Full numbers are in the shared drive. Questions? Just reply.</p>
</div>"#)
            .tags(&["Internal"]).to(ME_WORK).image("report-chart", art::chart()).done(),

        mail("inbox", "w10", AIKO, "Copy for the about page", day(5, 10, 15), r#"
<p>Hi Alex,</p>
<p>Here&rsquo;s the draft for the about page. I kept it short and warm, and ended with the open studio invitation.</p>
<p><em>&ldquo;We&rsquo;re a small studio that makes brands feel like they were always there.&rdquo;</em></p>
<p>Happy to cut it further.</p>
<p>Aiko</p>"#)
            .thread("w-about").to(ME_WORK).done(),

        mail("inbox", "w11", ("IT Help Desk", "help@kumostudio.example"), "Planned maintenance on Saturday", day(8, 13, 0), r#"
<p>The file server will be offline on Saturday from 8:00 to 10:00 AM for updates. Please save your work to the shared drive before you leave on Friday.</p>"#)
            .to(ME_WORK).done(),

        mail("inbox", "w12", SAM, "Re: Contract for the Fernhill project", day(9, 15, 40), r#"
<p>Hi Alex,</p>
<p>Thanks for sending this over. Our notes are attached; the main change is the delivery date for the final files.</p>
<p>Best,<br>Sam Okoye<br>Fernhill Tea</p>"#)
            .thread("w-contract").tags(&["Client"]).to(ME_WORK)
            .file("contract-notes.txt", "text/plain", text("Notes on the Fernhill contract\n\n1. Final files: move delivery to March 14.\n2. Two rounds of revisions per item.\n3. Invoices due in 30 days.\n"))
            .done(),

        mail("inbox", "w13", MINA, "Type pairing options", day(12, 14, 10), r#"
<p>Three pairings for the style guide, from safest to boldest. I lean towards the second one.</p>
<p>Mina</p>"#)
            .tags(&["Design"]).to(ME_WORK).done(),

        mail("inbox", "w14", THEO, "Retro notes", day(16, 16, 0), r#"
<p>Notes from the retro:</p>
<ul><li>Keep: Monday kickoffs, shared moodboards.</li><li>Change: fewer status meetings.</li><li>Try: a monthly show-and-tell.</li></ul>
<p>Theo</p>"#)
            .pinned().to(ME_WORK).done(),

        // Sent
        mail("sent", "ws1", ALEX_WORK, "Friday planning", day(1, 9, 30), r#"
<p>Hi Theo,</p>
<p>Can we fit the walkthrough and lunch into Friday? Morning is best for the client.</p>
<p>Alex</p>"#)
            .thread("w-friday").to("Theo Lindqvist <theo@kumostudio.example>").done(),

        mail("sent", "ws2", ALEX_WORK, "Re: Copy for the about page", day(5, 11, 2), r#"
<p>Love it, Aiko. Let&rsquo;s run with this. Maybe one line about the tea project?</p>
<p>Alex</p>"#)
            .thread("w-about").to("Aiko Tanaka <aiko@kumostudio.example>").done(),

        mail("sent", "ws3", ALEX_WORK, "Contract for the Fernhill project", day(10, 10, 0), r#"
<p>Hi Sam,</p>
<p>The contract for the label project is attached. Let me know if anything needs changing.</p>
<p>Alex</p>"#)
            .thread("w-contract").to("Sam Okoye <sam@fernhilltea.example>").done(),

        mail("sent", "ws4", ALEX_WORK, "Kickoff agenda", day(6, 8, 45), r#"
<p>Morning all! Agenda for today: last week&rsquo;s wins, the Fernhill timeline, and the open studio.</p>"#)
            .to("Studio <team@kumostudio.example>").done(),

        // Drafts
        mail("drafts", "wd1", ALEX_WORK, "Proposal: studio open house", day(2, 18, 20), r#"
<p>Hi team,</p>
<p>What if we opened the studio to neighbours one evening in spring? Drinks, a small show of recent work, and</p>"#)
            .to("Studio <team@kumostudio.example>").done(),

        // Other folders
        mail("clients", "wc1", JONAS, "Fernhill Tea: kickoff notes", day(20, 15, 0), r#"
<p>Kickoff notes: three tin sizes, a gift box, and a seasonal sleeve. The brand should feel calm and a little playful.</p>"#)
            .tags(&["Client"]).to(ME_WORK).done(),

        mail("receipts", "wr1", ("Studio Supplies", "orders@studiosupplies.example"), "Your order: sketchbooks and markers", day(18, 12, 0), r#"
<p>Thanks for your order! 6 sketchbooks and 2 marker sets are on their way.</p>"#)
            .tags(&["Finance"]).to(ME_WORK).done(),

        mail("archive", "wa1", ("People Team", "people@kumostudio.example"), "Welcome to Kumo Studio", day(55, 9, 0), r#"
<p>Welcome aboard, Alex! Your desk is by the window.</p>"#)
            .to(ME_WORK).done(),

        mail("archive", "wa2", PRIYA, "Q3 wrap-up", day(40, 16, 30), r#"
<p>We finished Q3 a little under budget. Thanks, everyone.</p>"#)
            .to(ME_WORK).done(),

        mail("junk", "wj1", ("Prize Center", "prizes@lucky-draw.example"), "Congratulations!!! You have been selected", day(2, 3, 14), r#"
<p>You have been selected for an exclusive reward. Click now to claim before it expires!</p>"#)
            .unread().to(ME_WORK).done(),

        mail("trash", "wt1", LENA, "Old: venue options", day(25, 11, 0), r#"
<p>Never mind, we booked the garden venue.</p>"#)
            .to(ME_WORK).done(),
    ];
    MailboxData { folders, messages: messages.into_iter().collect() }
}

// ── Home: a personal mailbox ─────────────────────────────────────────────────

fn home() -> MailboxData {
    let folders = standard_folders(&[("travel", "Travel")]);
    let messages = vec![
        mail("inbox", "h1", ("Jordan Rivera", "jordan@hoshi.example"), "Weekend hike?", ago(50), r#"
<p>Hey! The weather looks great on Saturday. Want to do the lake trail? I can pick you up at 8.</p>
<p>J</p>"#)
            .unread().to(ME_HOME).done(),

        mail("inbox", "h2", ("Lantern Books", "orders@lanternbooks.example"), "Your order has shipped", ago(240), r#"
<table cellpadding="0" cellspacing="0" width="100%" style="max-width: 560px; border: 1px solid #ece6dc; border-radius: 10px; overflow: hidden">
  <tr><td style="background: #3d5a80; color: #fdf6e3; padding: 18px 24px; font-family: Georgia, serif; font-size: 20px">Lantern Books</td></tr>
  <tr><td style="padding: 22px 24px 8px">
    <p style="font-size: 18px; font-weight: 600; margin: 0 0 6px">Good news, Alex! Your order is on its way.</p>
    <p style="margin: 0; color: #666">Order #48213 · Expected delivery Thursday</p>
  </td></tr>
  <tr><td style="padding: 16px 24px">
    <table cellpadding="0" cellspacing="0" width="100%"><tr>
      <td width="110" valign="top"><img src="cid:book-cover" width="96" height="137" alt="A Field Guide to Clouds" style="border-radius: 3px; box-shadow: 0 2px 6px rgba(0,0,0,0.2)"></td>
      <td valign="top" style="padding-left: 8px">
        <div style="font-weight: 600">A Field Guide to Clouds</div>
        <div style="color: #666; font-size: 13px">Paperback · Qty 1</div>
        <div style="margin-top: 8px; font-weight: 600">$18.00</div>
      </td>
    </tr></table>
  </td></tr>
  <tr><td style="padding: 0 24px 6px">
    <table cellpadding="0" cellspacing="0" width="100%" style="border-top: 1px solid #ece6dc; font-size: 14px">
      <tr><td style="padding-top: 10px; color: #666">Subtotal</td><td align="right" style="padding-top: 10px">$18.00</td></tr>
      <tr><td style="color: #666">Shipping</td><td align="right">Free</td></tr>
      <tr><td style="padding-top: 6px; font-weight: 600">Total</td><td align="right" style="padding-top: 6px; font-weight: 600">$18.00</td></tr>
    </table>
  </td></tr>
  <tr><td style="padding: 18px 24px 24px">
    <a href="https://lanternbooks.example/orders/48213" style="display: inline-block; background: #e0a458; color: #1f2a2a; text-decoration: none; font-weight: 600; padding: 10px 18px; border-radius: 6px">Track your package</a>
  </td></tr>
</table>
<p style="font-size: 12px; color: #999; max-width: 560px">You're getting this because you ordered from Lantern Books. Happy reading!</p>"#)
            .to(ME_HOME).image("book-cover", art::book()).done(),

        mail("inbox", "h8", ("Coastline Rail", "news@coastlinerail.example"), "Autumn escapes by the sea", day(1, 7, 15), r#"
<table cellpadding="0" cellspacing="0" width="100%" style="max-width: 600px; background: #fffaf3">
  <tr><td><img src="cid:coast-hero" width="600" height="260" alt="Sunset over the sea" style="display: block; width: 100%; height: auto"></td></tr>
  <tr><td style="padding: 24px 28px 8px">
    <div style="font-size: 12px; letter-spacing: 0.14em; text-transform: uppercase; color: #c96f4a">Autumn timetable</div>
    <div style="font-size: 26px; font-weight: 700; color: #2b2a33; margin: 6px 0 10px">Slow weekends by the sea</div>
    <p style="color: #4d4b55; margin: 0">Golden light, quiet beaches and warm caf&eacute;s. Our autumn timetable adds an extra morning train to the coast every Saturday.</p>
  </td></tr>
  <tr><td style="padding: 16px 20px">
    <table cellpadding="0" cellspacing="0" width="100%"><tr>
      <td width="50%" valign="top" style="padding: 8px">
        <img src="cid:card-forest" width="300" height="150" alt="Pine forest" style="width: 100%; height: auto; border-radius: 8px">
        <div style="font-weight: 600; margin-top: 8px; color: #2b2a33">The pine coast trail</div>
        <div style="font-size: 13px; color: #6b6875">A gentle 9 km walk from the station.</div>
      </td>
      <td width="50%" valign="top" style="padding: 8px">
        <img src="cid:card-lake" width="300" height="150" alt="A lake with a sailing boat" style="width: 100%; height: auto; border-radius: 8px">
        <div style="font-weight: 600; margin-top: 8px; color: #2b2a33">Lakeside day trip</div>
        <div style="font-size: 13px; color: #6b6875">Boats run until the end of October.</div>
      </td>
    </tr></table>
  </td></tr>
  <tr><td style="padding: 8px 28px 28px">
    <a href="https://coastlinerail.example/autumn" style="display: inline-block; background: #3d5a80; color: #ffffff; text-decoration: none; font-weight: 600; padding: 11px 20px; border-radius: 24px">See the autumn timetable</a>
  </td></tr>
  <tr><td style="padding: 16px 28px; background: #f3ece1; font-size: 12px; color: #8a8692">Coastline Rail · You're receiving this because you signed up for travel news.</td></tr>
</table>"#)
            .unread().to(ME_HOME)
            .image("coast-hero", art::coast())
            .image("card-forest", art::forest())
            .image("card-lake", art::lake())
            .done(),

        mail("inbox", "h3", ("Riverside Library", "holds@riversidelibrary.example"), "3 holds are ready for pickup", day(1, 8, 0), r#"
<p>Three items you reserved are waiting at the front desk. They&rsquo;ll be held for 7 days.</p>"#)
            .to(ME_HOME).done(),

        mail("inbox", "h4", ("Photo Club", "club@photowalk.example"), "November meetup: night photography", day(2, 19, 10), r#"
<p>This month we&rsquo;re heading to the harbour after sunset. Bring a tripod and a warm jacket!</p>
<p>Here&rsquo;s the members&rsquo; favourite from last year&rsquo;s night walk:</p>
<img src="cid:harbour" width="600" height="280" alt="The harbour at night under a crescent moon" style="max-width: 100%; height: auto; border-radius: 8px">
<p style="color: #666; font-size: 13px">Meet at the pier, 6:30 PM on Saturday.</p>"#)
            .unread().to(ME_HOME).image("harbour", art::harbour()).done(),

        mail("inbox", "h5", ("Rosa Rivera", "rosa@hoshi.example"), "The miso soup recipe", day(4, 12, 30), r#"
<p>Here&rsquo;s the recipe you asked for. The secret is to add the miso at the very end, off the heat.</p>
<p>Love,<br>Grandma</p>"#)
            .flagged().to(ME_HOME).done(),

        mail("inbox", "h6", ("Maple Street Apartments", "office@maplestreet.example"), "Rent receipt for November", day(6, 9, 0), r#"
<p>Thank you! Your receipt for November is attached.</p>"#)
            .to(ME_HOME)
            .file("receipt-november.txt", "text/plain", text("Maple Street Apartments\nReceipt: November rent\nPaid in full. Thank you!\n"))
            .done(),

        // A web image, so the email shows the "images blocked" bar (in the
        // demo the address doesn't exist, so "Show images" shows nothing).
        mail("inbox", "h7", ("Harbor Running Club", "results@harborrunning.example"), "Results from Sunday’s 10K", day(9, 18, 0), r#"
<img src="https://harborrunning.example/photos/finish-line.jpg" width="560" alt="Runners at the finish line" style="max-width: 100%">
<p>Great run, everyone! Your time: <strong>52:18</strong>, a new personal best.</p>"#)
            .to(ME_HOME).done(),

        mail("sent", "hs1", ALEX_HOME, "Birthday dinner plans", day(3, 20, 0), r#"
<p>How about Friday at 7? I&rsquo;ll book the noodle place.</p>"#)
            .to("Jordan Rivera <jordan@hoshi.example>").done(),

        mail("travel", "ht1", ("Coastline Rail", "tickets@coastlinerail.example"), "Your tickets to the coast", day(14, 10, 0), r#"
<p>Your e-tickets are attached. Seats 14A and 14B, departing 9:12 AM.</p>"#)
            .to(ME_HOME)
            .file("tickets.txt", "text/plain", text("Coastline Rail\nSeats 14A, 14B\nDeparts 9:12 AM\n"))
            .done(),
    ];
    MailboxData { folders, messages }
}
