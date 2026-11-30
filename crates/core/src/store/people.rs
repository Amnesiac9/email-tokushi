//! People you've exchanged mail with, for suggestions (meeting invitations).

use std::collections::HashMap;

use anyhow::Result;

use super::Store;
use crate::calendar::EventPerson;
use crate::provider::parse_addresses;

impl Store {
    /// People whose name or address contains `query`, most mailed first.
    pub async fn address_book(&self, query: &str, limit: usize) -> Result<Vec<EventPerson>> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let like = format!("%{}%", needle.replace(['%', '_'], ""));
        type Row = (Option<String>, Option<String>, Option<String>, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT from_name, from_address, to_addresses, cc_addresses FROM messages
             WHERE from_address LIKE ?1 OR from_name LIKE ?1 OR to_addresses LIKE ?1 OR cc_addresses LIKE ?1
             ORDER BY date_received DESC LIMIT 2000",
        )
        .bind(&like)
        .fetch_all(&self.pool)
        .await?;

        // Lower-case address → (name, times seen).
        let mut seen: HashMap<String, (String, String, u32)> = HashMap::new();
        let mut add = |name: &str, address: &str| {
            let address = address.trim();
            if !address.contains('@') {
                return;
            }
            let key = address.to_lowercase();
            if !key.contains(&needle) && !name.to_lowercase().contains(&needle) {
                return;
            }
            let entry = seen.entry(key).or_insert_with(|| (String::new(), address.to_string(), 0));
            if entry.0.is_empty() && !name.trim().is_empty() && !name.trim().eq_ignore_ascii_case(address) {
                entry.0 = name.trim().to_string();
            }
            entry.2 += 1;
        };
        for (from_name, from_address, to, cc) in rows {
            add(from_name.as_deref().unwrap_or_default(), from_address.as_deref().unwrap_or_default());
            for field in [to, cc].into_iter().flatten() {
                for (name, address) in parse_addresses(&field) {
                    add(&name, &address);
                }
            }
        }
        let mut people: Vec<(String, String, u32)> = seen.into_values().collect();
        people.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
        Ok(people.into_iter().take(limit).map(|(name, address, _)| EventPerson { name, address }).collect())
    }
}
