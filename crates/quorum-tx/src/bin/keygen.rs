use kaspa_addresses::{Address, Prefix, Version};
use rand::rngs::OsRng;
use secp256k1::{Keypair, Secp256k1};
use std::{collections::HashSet, fs, io::Write, path::PathBuf};

const NAMES: [&str; 14] = [
    "DEPLOYER_KEY", "MINER_KEY", "KEEPER_KEY", "ANCHOR_KEY",
    "ORACLE_KEY_1", "ORACLE_KEY_2", "ORACLE_KEY_3", "ORACLE_KEY_4",
    "ORACLE_KEY_5", "ORACLE_KEY_6", "ORACLE_KEY_7", "SENIOR_KEY", "JUNIOR_KEY", "_",
];

fn main() {
    let env_path: PathBuf = std::env::args().nth(1).expect("chemin du .env").into();
    let existing = fs::read_to_string(&env_path).unwrap_or_default();
    let present: HashSet<&str> = existing.lines().filter_map(|l| l.split('=').next()).collect();
    let secp = Secp256k1::new();
    let mut file = fs::OpenOptions::new().create(true).append(true).open(&env_path).unwrap();
    if !existing.is_empty() && !existing.ends_with('\n') {
        writeln!(file).unwrap();
    }
    for name in NAMES.iter().filter(|n| **n != "_") {
        if present.contains(name) {
            continue;
        }
        let kp = Keypair::new(&secp, &mut OsRng);
        writeln!(file, "{}={}", name, hex::encode(kp.secret_bytes())).unwrap();
        if *name == "DEPLOYER_KEY" {
            let (xonly, _) = kp.x_only_public_key();
            let addr = Address::new(Prefix::Testnet, Version::PubKey, &xonly.serialize());
            println!("DEPLOYER : {addr}");
        }
    }
}
