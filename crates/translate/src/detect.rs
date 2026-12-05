//! Which language a message is written in (on this computer, with whatlang's
//! trigram and script tables).  Codes are the ones the translation models
//! use: ISO 639-1 where there is one (`fr`, `nb`), and `zh-Hans` / `zh-Hant`
//! for Chinese by script.

use whatlang::Lang;

/// Fewer letters than this is too little to tell (a "Thanks!", a signature).
const MIN_LETTERS: usize = 40;

/// Text past this many characters adds little and costs time.
const MAX_CHARS: usize = 4000;

/// How sure whatlang must be (0–1).  Its own "reliable" mark (0.9) misses
/// many ordinary emails; lower lets mixed English text pass as another
/// language.
const MIN_CONFIDENCE: f64 = 0.6;

/// The language `text` is written in, or `None` when there's too little
/// text or the guess isn't sure enough.
pub fn detect(text: &str) -> Option<String> {
    let text = without_links(text);
    let text = match text.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => &text[..end],
        None => &text,
    };
    // A character of Chinese, Japanese or Korean carries about as much as a
    // few Latin letters, so a little English (a name, "JTB") would outweigh
    // a whole Japanese email when whatlang picks the main script.  With
    // enough of them, the Latin letters are left out.
    let cjk = text.chars().filter(|&c| is_cjk(c)).count();
    let latin = text.chars().filter(char::is_ascii_alphabetic).count();
    let owned;
    let text = if cjk >= CJK_MIN && cjk * CJK_WEIGHT >= latin {
        owned = text.chars().filter(|c| !c.is_ascii_alphabetic()).collect::<String>();
        owned.as_str()
    } else {
        text
    };
    if text.chars().filter(|c| c.is_alphabetic()).count() < MIN_LETTERS {
        return None;
    }
    let info = whatlang::detect(text)?;
    // Kana are only Japanese: whatlang gives 0.5 when they're 5–20% of the
    // Chinese characters (a kanji-heavy booking or invoice), still Japanese.
    let sure = info.confidence() >= MIN_CONFIDENCE || (info.lang() == Lang::Jpn && info.confidence() >= 0.5);
    if !sure {
        return None;
    }
    let code = match info.lang() {
        Lang::Cmn => chinese_script(text),
        lang => code(lang),
    };
    Some(code.to_string())
}

/// Chinese, Japanese and Korean characters (Han, kana, Hangul) needed before
/// Latin letters are ignored, and how many Latin letters each one is worth.
const CJK_MIN: usize = 20;
const CJK_WEIGHT: usize = 3;

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30ff}'   // hiragana, katakana
        | '\u{3400}'..='\u{4dbf}' // Han extension A
        | '\u{4e00}'..='\u{9fff}' // Han
        | '\u{f900}'..='\u{faff}' // Han compatibility
        | '\u{ac00}'..='\u{d7af}' // Hangul syllables
        | '\u{1100}'..='\u{11ff}' // Hangul jamo
        | '\u{ff66}'..='\u{ff9f}' // half-width katakana
    )
}

/// `text` without web addresses and email addresses: tracking links can
/// hold more letters than the message, and they're no language.  Words of
/// ASCII between spaces or other scripts are dropped when they have `://`,
/// an `@` or start with `www.`.
fn without_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        let link = run.contains("://") || run.contains('@') || run.to_ascii_lowercase().starts_with("www.");
        if !link {
            out.push_str(run);
        } else {
            out.push(' ');
        }
        run.clear();
    };
    for c in text.chars() {
        if c.is_ascii_graphic() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// The model code for a language whatlang knows.
fn code(lang: Lang) -> &'static str {
    match lang {
        Lang::Epo => "eo",
        Lang::Eng => "en",
        Lang::Rus => "ru",
        Lang::Cmn => "zh-Hans",
        Lang::Spa => "es",
        Lang::Por => "pt",
        Lang::Ita => "it",
        Lang::Ben => "bn",
        Lang::Fra => "fr",
        Lang::Deu => "de",
        Lang::Ukr => "uk",
        Lang::Kat => "ka",
        Lang::Ara => "ar",
        Lang::Hin => "hi",
        Lang::Jpn => "ja",
        Lang::Heb => "he",
        Lang::Yid => "yi",
        Lang::Pol => "pl",
        Lang::Amh => "am",
        Lang::Jav => "jv",
        Lang::Kor => "ko",
        Lang::Nob => "nb",
        Lang::Dan => "da",
        Lang::Swe => "sv",
        Lang::Fin => "fi",
        Lang::Tur => "tr",
        Lang::Nld => "nl",
        Lang::Hun => "hu",
        Lang::Ces => "cs",
        Lang::Ell => "el",
        Lang::Bul => "bg",
        Lang::Bel => "be",
        Lang::Mar => "mr",
        Lang::Kan => "kn",
        Lang::Ron => "ro",
        Lang::Slv => "sl",
        Lang::Hrv => "hr",
        Lang::Srp => "sr",
        Lang::Mkd => "mk",
        Lang::Lit => "lt",
        Lang::Lav => "lv",
        Lang::Est => "et",
        Lang::Tam => "ta",
        Lang::Vie => "vi",
        Lang::Urd => "ur",
        Lang::Tha => "th",
        Lang::Guj => "gu",
        Lang::Uzb => "uz",
        Lang::Pan => "pa",
        Lang::Aze => "az",
        Lang::Ind => "id",
        Lang::Tel => "te",
        Lang::Pes => "fa",
        Lang::Mal => "ml",
        Lang::Ori => "or",
        Lang::Mya => "my",
        Lang::Nep => "ne",
        Lang::Sin => "si",
        Lang::Khm => "km",
        Lang::Tuk => "tk",
        Lang::Aka => "ak",
        Lang::Zul => "zu",
        Lang::Sna => "sn",
        Lang::Afr => "af",
        Lang::Lat => "la",
        Lang::Slk => "sk",
        Lang::Cat => "ca",
        Lang::Tgl => "tl",
        Lang::Hye => "hy",
        Lang::Cym => "cy",
    }
}

/// Simplified or Traditional Chinese, from common characters that differ
/// between the two (这 / 這, 们 / 們 ...).  Simplified when it can't tell.
fn chinese_script(text: &str) -> &'static str {
    const SIMPLIFIED: &str = "这们说时会来对发国为个后过还没现见问开关长东车门书话请谢认让经实机电点么";
    const TRADITIONAL: &str = "這們說時會來對發國為個後過還沒現見問開關長東車門書話請謝認讓經實機電點麼";
    let (mut simplified, mut traditional) = (0, 0);
    for c in text.chars() {
        if SIMPLIFIED.contains(c) {
            simplified += 1;
        } else if TRADITIONAL.contains(c) {
            traditional += 1;
        }
    }
    if traditional > simplified { "zh-Hant" } else { "zh-Hans" }
}

#[cfg(test)]
mod tests {
    use super::detect;

    #[test]
    fn common_languages() {
        let cases = [
            ("en", "Hi Sam, thanks for sending the contract over. I've read it and I'm happy with the changes to section four. Could we meet on Thursday to sign it?"),
            ("fr", "Bonjour Jean, merci pour votre message. Nous avons bien reçu votre commande et elle sera expédiée demain matin. Cordialement, Marie"),
            ("de", "Hallo Anna, vielen Dank für deine Nachricht. Ich habe die Unterlagen erhalten und melde mich nächste Woche bei dir. Viele Grüße, Thomas"),
            ("es", "Hola Carlos, gracias por tu correo. Te envío el presupuesto actualizado con los cambios que hablamos ayer por teléfono. Un saludo, Lucía"),
            ("ja", "お世話になっております。先日お送りした資料について、ご確認いただけましたでしょうか。ご不明な点がございましたら、お気軽にお問い合わせください。"),
            ("ru", "Здравствуйте, Иван! Спасибо за ваше письмо. Мы получили все документы, которые вы отправили на прошлой неделе, и сейчас внимательно их изучаем. Ответим вам до конца недели, а если появятся вопросы, обязательно позвоним. С уважением, Ольга"),
            ("zh-Hans", "你好，谢谢你的邮件。我们已经收到了你发来的文件，这个问题我们会在下周开会时讨论，然后再给你回复。"),
            ("zh-Hant", "你好，謝謝你的郵件。我們已經收到了你發來的文件，這個問題我們會在下週開會時討論，然後再給你回覆。"),
        ];
        for (want, text) in cases {
            assert_eq!(detect(text).as_deref(), Some(want), "{text}");
        }
    }

    /// A Japanese booking email: kanji-heavy, with long tracking links and an English name.
    #[test]
    fn japanese_with_links() {
        let link = |n: u32| format!("https://www.example-travel.co.jp/mypage/booking/detail?bookingId=ABCDEFGHIJ{n}&utm_source=mail&utm_medium=email&utm_campaign=reservation_confirmation&token=QWERTYUIOPASDFGHJKLZXCVBNMqwertyuiopasdfghjklzxcvbnm");
        let text = format!(
            "John Moreau 様 この度はJTBをご利用いただき誠にありがとうございます。ご予約内容をご案内いたします。\
             予約番号 ABC123 宿泊施設 京都駅前旅館 宿泊日 2027年1月15日 人数 大人2名 合計金額 48,000円 \
             支払方法 クレジットカード決済完了 ご予約の確認・変更・取消はこちら {} {} 予約詳細 {} お問い合わせ {} \
             JTB予約センター TEL 0570-000-000 support@example-travel.co.jp",
            link(1), link(2), link(3), link(4)
        );
        assert_eq!(detect(&text).as_deref(), Some("ja"));
    }

    #[test]
    fn kanji_heavy_japanese() {
        let text = "予約番号 宿泊施設 東京都千代田区丸の内一丁目 宿泊日 二〇二七年一月十五日 人数 大人二名 料金 合計金額 支払方法 \
                    決済完了 予約確認 変更 取消 受付時間 平日午前十時から午後六時まで 宿泊約款 個人情報保護方針 をご確認ください";
        assert_eq!(detect(text).as_deref(), Some("ja"));
    }

    #[test]
    fn links_dont_count() {
        assert_eq!(super::without_links("見る https://a.example/x?y=1 です"), "見る   です");
        assert_eq!(super::without_links("こちらhttps://a.example/xから"), "こちら から");
        assert_eq!(super::without_links("mail me@example.com or www.example.com now"), "mail   or   now");
    }

    #[test]
    fn too_little_text() {
        assert_eq!(detect("Merci !"), None);
        assert_eq!(detect("Thanks, John"), None);
        assert_eq!(detect("12/04 10:30 — 555-0100"), None);
    }

    /// English is never taken for another language (unsure is fine: no banner).
    #[test]
    fn everyday_english_isnt_foreign() {
        let texts = [
            "Sounds good, see you then. Let me know if anything changes on your end before the meeting.",
            "Hi team, quick update: the release is on track for Monday. QA signed off on the build this morning. Cheers, Dana",
            "Thanks!\n\nJohn Smith\nSenior Engineer | Acme Corp\n+1 555 0100 | john@acme.example",
            "Your order #48213 has shipped! Track your package with the link below. Questions? Reply to this email.",
            "Reminder: the team lunch is moved to Friday at noon. Please RSVP by Wednesday so we can book a table.",
            "Can you take a look at the attached invoice and approve it when you get a chance? Thanks so much.",
        ];
        for text in texts {
            let got = detect(text);
            assert!(got.is_none() || got.as_deref() == Some("en"), "{text}: {got:?}");
        }
    }
}

