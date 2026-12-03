//! JSON data files kept next to the link database, one file per link name.

use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::references::Reference;

/// Bytes that JavaScript's `encodeURIComponent` leaves as they are.
const fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
        )
}

/// Encode text like JavaScript's `encodeURIComponent`.
///
/// Generated names such as `menu-item-3f2a9c1b7d4e` stay as they are, and a
/// name taken from a request (`../escape`) cannot leave the data directory.
pub fn encode_uri_component(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if is_unreserved(byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// The data file of a link: `<dir>/<encoded name>.json`.
pub fn data_file(dir: &Path, id: &Reference) -> PathBuf {
    let stem = match id {
        Reference::Name(name) => encode_uri_component(name),
        Reference::Address(address) => address.to_string(),
    };
    dir.join(format!("{stem}.json"))
}

/// Write `data` as pretty-printed JSON, creating the directory if needed.
pub async fn save_json(dir: &Path, id: &Reference, data: &Value) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let text = serde_json::to_string_pretty(data).map_err(std::io::Error::other)?;
    tokio::fs::write(data_file(dir, id), text).await
}

/// Read a data file; None when there is none.
pub async fn load_json<E>(dir: &Path, id: &Reference) -> Result<Option<Value>, E>
where
    E: From<std::io::Error> + From<serde_json::Error>,
{
    match tokio::fs::read_to_string(data_file(dir, id)).await {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Remove a data file. Returns false when there was none.
pub async fn remove_json(dir: &Path, id: &Reference) -> std::io::Result<bool> {
    match tokio::fs::remove_file(data_file(dir, id)).await {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

async fn json_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            files.push(path);
        }
    }
    Ok(files)
}

/// Number of `.json` files in a directory (0 when it does not exist).
pub async fn count_json_files(dir: &Path) -> std::io::Result<usize> {
    Ok(json_files(dir).await?.len())
}

/// Remove the `.json` files of a directory.
pub async fn clear_json_files(dir: &Path) -> std::io::Result<()> {
    for file in json_files(dir).await? {
        match tokio::fs::remove_file(&file).await {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Year, month and day of a day count since 1970-01-01 (proleptic
/// Gregorian calendar, Howard Hinnant's `civil_from_days`).
const fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + (month <= 2) as u64;
    (year, month, day)
}

fn format_timestamp(since_epoch: std::time::Duration) -> String {
    let seconds = since_epoch.as_secs();
    let (year, month, day) = civil_from_days(seconds / 86_400);
    let time = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        time / 3600,
        time % 3600 / 60,
        time % 60,
        since_epoch.subsec_millis()
    )
}

/// The current time in UTC like JavaScript's `toISOString()`:
/// `2026-01-31T12:34:56.789Z`.
pub fn iso_timestamp() -> String {
    format_timestamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn encodes_like_encode_uri_component() {
        assert_eq!(
            encode_uri_component("menu-item-3f2a9c1b7d4e"),
            "menu-item-3f2a9c1b7d4e"
        );
        assert_eq!(encode_uri_component("../escape"), "..%2Fescape");
        assert_eq!(encode_uri_component("a b/ü!~*'()"), "a%20b%2F%C3%BC!~*'()");
        assert_eq!(
            data_file(Path::new("d"), &Reference::from("../x")),
            Path::new("d").join("..%2Fx.json")
        );
        assert_eq!(
            data_file(Path::new("d"), &Reference::from(7)),
            Path::new("d").join("7.json")
        );
    }

    #[test]
    fn formats_timestamps_like_to_iso_string() {
        assert_eq!(format_timestamp(Duration::ZERO), "1970-01-01T00:00:00.000Z");
        // 2000-02-29 (a leap day) and 2024-01-01
        assert_eq!(
            format_timestamp(Duration::from_millis(11_016 * 86_400_000 + 3_723_004)),
            "2000-02-29T01:02:03.004Z"
        );
        assert_eq!(
            format_timestamp(Duration::from_secs(19_723 * 86_400 - 1)),
            "2023-12-31T23:59:59.000Z"
        );
        assert_eq!(iso_timestamp().len(), "1970-01-01T00:00:00.000Z".len());
    }

    #[tokio::test]
    async fn saves_loads_counts_and_clears_files() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("nested");
        let id = Reference::from("../escape");
        assert_eq!(count_json_files(&data_dir).await.unwrap(), 0);
        let loaded: Result<_, std::io::Error> = load_json(&data_dir, &id).await;
        assert_eq!(loaded.unwrap(), None);

        save_json(&data_dir, &id, &serde_json::json!({ "label": "x" }))
            .await
            .unwrap();
        let names: Vec<_> = std::fs::read_dir(&data_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["..%2Fescape.json"]);
        let loaded: Result<_, std::io::Error> = load_json(&data_dir, &id).await;
        assert_eq!(loaded.unwrap(), Some(serde_json::json!({ "label": "x" })));
        assert_eq!(count_json_files(&data_dir).await.unwrap(), 1);

        assert!(remove_json(&data_dir, &id).await.unwrap());
        assert!(!remove_json(&data_dir, &id).await.unwrap());
        save_json(&data_dir, &Reference::from("a"), &serde_json::json!(1))
            .await
            .unwrap();
        std::fs::write(data_dir.join("keep.txt"), "x").unwrap();
        clear_json_files(&data_dir).await.unwrap();
        assert_eq!(count_json_files(&data_dir).await.unwrap(), 0);
        assert!(data_dir.join("keep.txt").exists());
    }
}
