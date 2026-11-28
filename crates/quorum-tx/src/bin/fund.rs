use quorum_tx::{client::*, env, ledger};
use std::path::Path;

#[tokio::main]
async fn main() {
    let name = std::env::args().nth(1).expect("nom de la clé à financer");
    let kas: u64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).expect("montant en KAS");
    let vars = env::load(Path::new(".env"));
    let deployer = env::secret(&vars, "DEPLOYER_KEY").unwrap();
    let target = address_of(&env::secret(&vars, &name).unwrap());
    let tn = Tn10::connect().await.expect("connexion TN10");
    let utxos = tn.utxos(&address_of(&deployer)).await.unwrap();
    let funding = utxos.into_iter().max_by_key(|(_, e)| e.amount).expect("aucun UTXO");
    let amount = kas * 100_000_000;
    let tx = build_payload_tx(&deployer, funding, vec![(target, amount)], 1_000_000, vec![]).expect("construction");
    let txid = tn.submit(&tx).await.expect("envoi");
    ledger::record(Path::new("out/testnet_txids.json"), &txid, &format!("financement de {name}"), amount).unwrap();
    println!("{txid}");
}
