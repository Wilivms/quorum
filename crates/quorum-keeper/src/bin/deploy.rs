use kaspa_consensus_core::{
    hashing::covenant_id::covenant_id,
    sign::sign,
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{ComputeCommit, CovenantBinding, SignableTransaction, Transaction, TransactionInput, TransactionOutput},
};
use quorum_keeper::*;
use quorum_tx::{client::*, env, ledger};
use std::path::Path;

#[tokio::main]
async fn main() {
    let vars = env::load(Path::new(".env"));
    let deployer = env::secret(&vars, "DEPLOYER_KEY").unwrap();
    let batch = load_batch();
    let tn = Tn10::connect().await.expect("connexion TN10");
    let me = address_of(&deployer);
    let (outpoint, entry) = tn.utxos(&me).await.unwrap().into_iter().max_by_key(|(_, e)| e.amount).expect("aucun UTXO");

    let state = State::default();
    let acc = compile(&state, pubkeys_value(&batch));
    let value: u64 = 10 * 100_000_000;
    let mut acc_out = TransactionOutput::new(value, kaspa_txscript::pay_to_script_hash_script(&bytecode(&acc)));
    let id = covenant_id(outpoint, std::iter::once((0u32, &acc_out)));
    acc_out.covenant = Some(CovenantBinding::new(0, id));
    let fee = 2_000_000;
    let change = TransactionOutput::new(entry.amount - value - fee, kaspa_txscript::pay_to_address_script(&me));
    let input = TransactionInput::new_with_mass(outpoint, vec![], 0, ComputeCommit::ComputeBudget(10.into()));
    let tx = Transaction::new(1, vec![input], vec![acc_out, change], 0, SUBNETWORK_ID_NATIVE, 0, vec![]);
    let signed = sign(SignableTransaction::with_entries(tx, vec![entry]), keypair(&deployer));
    let txid = tn.submit(&signed).await.expect("envoi");
    ledger::record(Path::new("out/testnet_txids.json"), &txid, "création du covenant accumulateur (genèse, 10 KAS)", value).unwrap();
    store::save(&store::Saved { covenant_id: id.to_string(), txid: txid.clone(), index: 0, value, state });
    println!("covenant {id}\ntx {txid}");
}
