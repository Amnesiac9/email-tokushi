//! The search box over cached mail: results, close matches, and what matched.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use sqlx::AssertSqlSafe;

use super::messages::Scope;
use super::Store;
use crate::provider::parse_addresses;
use crate::search::{Field, ParsedSearch, Pattern};
use crate::types::{MessageAttachment, MessageSummary, PersonResult, SearchHit, SearchHitKind, SearchRequest, SearchResults};

/// Close matches shown at most.
const RELATED_LIMIT: u32 = 50;

#[derive(sqlx::FromRow)]
struct HitRow {
    id:           i64,
    subject:      Option<String>,
    from_name:    Option<String>,
    from_address: Option<String>,
    preview:      Option<String>,
    body_text:    Option<String>,
    to_addresses: Option<String>,
    cc_addresses: Option<String>,
    attachments:  Option<String>,
}

impl Store {
    pub async fn search_mail(&self, req: &SearchRequest) -> Result<SearchResults> {
        let parsed = ParsedSearch::parse(&req.text);
        let mut results = SearchResults { warnings: parsed.warnings.clone(), ..Default::default() };
        if parsed.is_empty() {
            return Ok(results);
        }
        let folder = req.folder.clone().map(|f| [f]);
        let scope = match &folder {
            Some(f) => Scope::Folders(f),
            None => Scope::Accounts(&req.account_ids),
        };
        let filter = |p: &ParsedSearch| {
            let mut f = p.sql(req.attachments_only);
            if req.attachments_only {
                f.sql = format!("has_attachments = 1 AND ({})", f.sql);
            }
            f
        };
        results.messages = self.query_messages(scope, Some(&filter(&parsed)), req.query, 0, req.limit).await?;

        if parsed.has_property_terms() {
            let mut names = HashMap::new();
            for address in parsed.exact_addresses() {
                if let Some(name) = self.name_of(&address).await? {
                    names.insert(address, name);
                }
            }
            let relaxed = parsed.relaxed(|a| names.get(a).cloned());
            let shown: HashSet<i64> = results.messages.iter().map(|m| m.id).collect();
            let near = self.query_messages(scope, Some(&filter(&relaxed)), req.query, 0, RELATED_LIMIT * 2).await?;
            results.related = near.into_iter().filter(|m| !shown.contains(&m.id)).take(RELATED_LIMIT as usize).collect();
        }

        results.highlight = parsed.highlights();
        let listed: Vec<&MessageSummary> = results.messages.iter().chain(&results.related).collect();
        results.hits = self.search_hits(&parsed, &results.highlight, &listed, req.attachments_only).await?;
        Ok(results)
    }

    /// The name an address sends as most often.
    async fn name_of(&self, address: &str) -> Result<Option<String>> {
        let name: Option<(String,)> = sqlx::query_as(
            "SELECT from_name FROM messages
             WHERE lower(from_address) = ? AND trim(COALESCE(from_name, '')) <> ''
             GROUP BY from_name ORDER BY COUNT(*) DESC LIMIT 1",
        )
        .bind(address)
        .fetch_optional(&self.pool)
        .await?;
        Ok(name.map(|(n,)| n).filter(|n| !n.eq_ignore_ascii_case(address)))
    }

    /// What matched, for messages whose list row wouldn't show it.
    async fn search_hits(
        &self,
        parsed: &ParsedSearch,
        words: &[String],
        messages: &[&MessageSummary],
        attachments_only: bool,
    ) -> Result<Vec<SearchHit>> {
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        let mut hits = Vec::new();
        let recipients = parsed.recipient_patterns();
        let files = attachments_only || parsed.names_attachments();
        for chunk in messages.chunks(400) {
            let sql = format!(
                "SELECT id, subject, from_name, from_address, preview, body_text, to_addresses, cc_addresses, attachments
                 FROM messages WHERE id IN ({})",
                vec!["?"; chunk.len()].join(",")
            );
            let mut q = sqlx::query_as::<_, HitRow>(AssertSqlSafe(sql));
            for m in chunk {
                q = q.bind(m.id);
            }
            for row in q.fetch_all(&self.pool).await? {
                if let Some(hit) = hit_for(&row, &recipients, words, files) {
                    hits.push(hit);
                }
            }
        }
        Ok(hits)
    }

    /// People whose name or address has every word, most mailed first.
    pub async fn search_people(&self, words: &[String], limit: usize) -> Result<Vec<PersonResult>> {
        let Some(first) = words.iter().max_by_key(|w| w.len()) else { return Ok(Vec::new()) };
        let needles: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
        let like = format!("%{}%", first.to_lowercase().replace(['%', '_'], ""));
        type Row = (Option<String>, Option<String>, Option<String>, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT from_name, from_address, to_addresses, cc_addresses FROM messages
             WHERE from_address LIKE ?1 OR from_name LIKE ?1 OR to_addresses LIKE ?1 OR cc_addresses LIKE ?1
             ORDER BY date_received DESC LIMIT 5000",
        )
        .bind(&like)
        .fetch_all(&self.pool)
        .await?;
        let mut seen: HashMap<String, PersonResult> = HashMap::new();
        let mut add = |name: &str, address: &str| {
            let address = address.trim();
            if !address.contains('@') {
                return;
            }
            let hay = format!("{} {}", name.to_lowercase(), address.to_lowercase());
            if !needles.iter().all(|n| hay.contains(n)) {
                return;
            }
            let entry = seen.entry(address.to_lowercase()).or_insert_with(|| PersonResult {
                name:    String::new(),
                address: address.to_string(),
                count:   0,
            });
            let name = name.trim();
            if entry.name.is_empty() && !name.is_empty() && !name.eq_ignore_ascii_case(address) {
                entry.name = name.to_string();
            }
            entry.count += 1;
        };
        for (from_name, from_address, to, cc) in rows {
            add(from_name.as_deref().unwrap_or_default(), from_address.as_deref().unwrap_or_default());
            for field in [to, cc].into_iter().flatten() {
                for (name, address) in parse_addresses(&field) {
                    add(&name, &address);
                }
            }
        }
        let mut people: Vec<PersonResult> = seen.into_values().collect();
        people.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.address.cmp(&b.address)));
        people.truncate(limit);
        Ok(people)
    }
}

/// Lower-case, one char for one char (so positions carry over).
fn lower_chars(s: &str) -> Vec<char> {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

fn find_chars(hay: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

fn contains_any(text: &str, words: &[Vec<char>]) -> bool {
    let hay = lower_chars(text);
    words.iter().any(|w| find_chars(&hay, w).is_some())
}

/// Some text around the first match: about 40 characters before, the rest
/// up to ~160, on word boundaries.
pub(crate) fn snippet(text: &str, words: &[Vec<char>]) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let hay = lower_chars(text);
    let at = words.iter().filter_map(|w| find_chars(&hay, w)).min()?;
    let mut start = at.saturating_sub(40);
    while start > 0 && start < at && !chars[start - 1].is_whitespace() {
        start += 1;
    }
    let mut end = (start + 160).min(chars.len());
    while end < chars.len() && end > at && !chars[end].is_whitespace() {
        end -= 1;
    }
    if end <= at {
        end = (at + 120).min(chars.len());
    }
    let body: String = chars[start..end].iter().collect();
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(format!("{}{}{}", if start > 0 { "…" } else { "" }, body, if end < chars.len() { "…" } else { "" }))
}

fn hit_for(row: &HitRow, recipients: &[(Field, Pattern)], words: &[String], files: bool) -> Option<SearchHit> {
    let needles: Vec<Vec<char>> = words.iter().map(|w| lower_chars(w)).collect();
    let hit = |kind, text: String, attachments: Vec<String>| Some(SearchHit { message_id: row.id, kind, text, attachments });

    if files {
        let mut names: Vec<String> = row
            .attachments
            .as_deref()
            .and_then(|j| serde_json::from_str::<Vec<MessageAttachment>>(j).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.name)
            .collect();
        // Matching names first.
        names.sort_by_key(|n| !contains_any(n, &needles));
        return hit(SearchHitKind::Attachment, String::new(), names);
    }

    // A recipient the search asked for.
    let from = format!("{} {}", row.from_name.as_deref().unwrap_or_default(), row.from_address.as_deref().unwrap_or_default());
    for (field, pattern) in recipients {
        let wanted = lower_chars(&pattern.text.replace(['*', '?'], ""));
        if *field == Field::Participants && find_chars(&lower_chars(&from), &wanted).is_some() {
            continue;
        }
        for (kind, list) in [(SearchHitKind::To, &row.to_addresses), (SearchHitKind::Cc, &row.cc_addresses)] {
            if *field == Field::To && kind == SearchHitKind::Cc || *field == Field::Cc && kind == SearchHitKind::To {
                continue;
            }
            for (name, address) in parse_addresses(list.as_deref().unwrap_or_default()) {
                let entry = format!("{name} {address}");
                if find_chars(&lower_chars(&entry), &wanted).is_some() {
                    let shown = if name.trim().is_empty() { address } else { format!("{} <{address}>", name.trim()) };
                    return hit(kind, shown, Vec::new());
                }
            }
        }
    }

    // Words found only in the text: a bit of it.
    if needles.is_empty() {
        return None;
    }
    let shown = [&row.subject, &row.from_name, &row.from_address, &row.preview];
    if shown.iter().any(|f| contains_any(f.as_deref().unwrap_or_default(), &needles)) {
        return None;
    }
    let text = snippet(row.body_text.as_deref().unwrap_or_default(), &needles)?;
    hit(SearchHitKind::Body, text, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_cut_on_words() {
        let words = vec![lower_chars("budget")];
        let text = format!("{} the Budget is attached {}", "word ".repeat(30), "more ".repeat(60));
        let s = snippet(&text, &words).unwrap();
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        assert!(s.contains("the Budget is attached"));
        assert!(s.chars().count() <= 170, "{}", s.chars().count());
        assert_eq!(snippet("short budget note", &words).as_deref(), Some("short budget note"));
        assert_eq!(snippet("nothing here", &words), None);
    }
}
