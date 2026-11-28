use quorum_tx::{client::*, env, ledger};
use std::path::Path;

#[tokio::main]
async fn main() {
    let label = std::env::args().nth(1).unwrap_or_else(|| "QRM1 anchor".into());
    let vars = env::load(Path::new(".env"));
    let key = env::secret(&vars, "ANCHOR_KEY").expect("clé");
    let deployer = env::secret(&vars, "DEPLOYER_KEY").expect("clé");
    let tn = Tn10::connect().await.expect("connexion TN10");
    let anchor_addr = address_of(&key);
    let dep_addr = address_of(&deployer);
    let utxos = tn.utxos(&dep_addr).await.expect("utxos");
    let funding = utxos.into_iter().max_by_key(|(_, e)| e.amount).expect("aucun UTXO");
    let amount = 100 * 100_000_000u64;
    let tx = build_payload_tx(&deployer, funding, vec![(anchor_addr, amount)], 1_000_000, label.as_bytes().to_vec())
        .expect("construction");
    let txid = tn.submit(&tx).await.expect("envoi");
    ledger::record(Path::new("out/testnet_txids.json"), &txid, &format!("financement ANCHOR + payload « {label} »"), amount).unwrap();
    println!("{txid}");
}
