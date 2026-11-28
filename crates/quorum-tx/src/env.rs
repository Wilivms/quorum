use std::{collections::HashMap, fs, path::Path};

pub fn load(path: &Path) -> HashMap<String, String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

pub fn secret(vars: &HashMap<String, String>, name: &str) -> Result<[u8; 32], String> {
    let raw = vars.get(name).ok_or_else(|| format!("{name} absente du .env"))?;
    let bytes = hex::decode(raw).map_err(|_| format!("{name} n'est pas de l'hexadécimal"))?;
    bytes.try_into().map_err(|_| format!("{name} n'a pas 32 octets"))
}
