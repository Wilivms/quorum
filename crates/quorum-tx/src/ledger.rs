use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Serialize, Deserialize, Clone)]
pub struct TxRecord {
    pub txid: String,
    pub purpose: String,
    pub amount_sompi: u64,
    pub explorer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

pub fn record(path: &Path, txid: &str, purpose: &str, amount_sompi: u64) -> std::io::Result<()> {
    let mut all: Vec<TxRecord> = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    all.push(TxRecord {
        txid: txid.to_string(),
        purpose: purpose.to_string(),
        amount_sompi,
        explorer: format!("{}{}", crate::network::EXPLORER_TX, txid),
        note: None,
    });
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, serde_json::to_string_pretty(&all).unwrap())
}
