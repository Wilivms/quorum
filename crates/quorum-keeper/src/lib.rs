use kaspa_consensus_core::{
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{ComputeCommit, CovenantBinding, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput},
};
use kaspa_hashes::Hash;
use quorum_tx::witness::Witness;
use serde::Deserialize;
use silverscript_abi::{encode_contract_entry_sig_script, ArtifactValue, SilAbiArtifact};
use silverscript_lang::compiler::{compile_to_sil_abi_artifact_with_options, CompileOptions};

pub mod chain;

pub const SOURCE: &str = include_str!("../../../contracts/accumulator.sil");
pub const LO_BYTES: i64 = 4;
pub const MS_PER_UNIT: i64 = 1000;
pub const K100: i64 = 2011656;
pub const FEE: u64 = 10_000_000;
pub const COMPUTE_BUDGET: u16 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct State {
    pub ts: i64,
    pub work: i64,
    pub blue_score: i64,
    pub sum_dt: i64,
    pub sum_h_dt: i64,
    pub last_h: i64,
    pub sum_p_dt: i64,
    pub sum_hp_dt: i64,
    pub last_price: i64,
}

#[derive(Deserialize, Clone)]
pub struct PriceBatch {
    pub price_e8: i64,
    pub timestamp: i64,
    pub voters: Vec<i64>,
    pub signatures: Vec<String>,
    pub pubkeys: Vec<String>,
}

pub fn pubkeys_value(batch: &PriceBatch) -> ArtifactValue {
    ArtifactValue::Array(batch.pubkeys.iter().map(|p| ArtifactValue::Bytes(hex::decode(p).unwrap())).collect())
}

pub fn compile(s: &State, oracles: ArtifactValue) -> SilAbiArtifact {
    let mut args: Vec<ArtifactValue> =
        [s.ts, s.work, s.blue_score, s.sum_dt, s.sum_h_dt, s.last_h, s.sum_p_dt, s.sum_hp_dt, s.last_price, LO_BYTES, MS_PER_UNIT, K100]
            .into_iter()
            .map(ArtifactValue::Int)
            .collect();
    args.push(oracles);
    compile_to_sil_abi_artifact_with_options(SOURCE, &args, CompileOptions::default()).expect("compilation de l'accumulateur")
}

pub fn bytecode(a: &SilAbiArtifact) -> Vec<u8> {
    a.contracts.values().next().unwrap().compiled.bytecode.clone()
}

pub fn expected_next(prev: &State, w: &Witness, batch: &PriceBatch) -> State {
    let subsidy = i64::from_le_bytes(w.payload[8..16].try_into().unwrap());
    let mut work = 0i64;
    for b in &w.work_hi {
        work = work * 256 + *b as i64;
    }
    let mut next = State { ts: w.ts as i64, work, blue_score: w.blue_score as i64, last_price: batch.price_e8, ..*prev };
    if prev.ts > 0 {
        let dt = (w.ts as i64 - prev.ts) / MS_PER_UNIT;
        let dw = work - prev.work;
        let h = subsidy * dt * K100 / dw / 100;
        next.sum_dt = prev.sum_dt + dt;
        next.sum_h_dt = prev.sum_h_dt + h * dt;
        next.last_h = h;
        next.sum_p_dt = prev.sum_p_dt + batch.price_e8 * dt;
        next.sum_hp_dt = prev.sum_hp_dt + (batch.price_e8 * (h / 1000) / 100_000) * dt;
    }
    next
}

pub fn storage_mass_one_to_one(value_in: u64, value_out: u64) -> u64 {
    const C: u64 = 1_000_000_000_000;
    const P2: u64 = 4;
    (C * P2 / value_out).saturating_sub(C * P2 / value_in)
}

pub fn refresh_args(w: &Witness, b: &PriceBatch) -> Vec<ArtifactValue> {
    vec![
        ArtifactValue::Bytes(w.block_hash.as_bytes().to_vec()),
        ArtifactValue::Bytes(w.parent_commit.as_bytes().to_vec()),
        ArtifactValue::Bytes(w.activity_root.as_bytes().to_vec()),
        ArtifactValue::Int(w.ts as i64),
        ArtifactValue::Int(w.daa as i64),
        ArtifactValue::Int(w.blue_score as i64),
        ArtifactValue::Bytes(w.merged_hash.as_bytes().to_vec()),
        ArtifactValue::Bytes(w.work_hi.clone()),
        ArtifactValue::Bytes(w.work_lo.clone()),
        ArtifactValue::Bytes(w.payload.clone()),
        ArtifactValue::Bytes(w.path.clone()),
        ArtifactValue::Int(w.depth as i64),
        ArtifactValue::Int(b.price_e8),
        ArtifactValue::Int(b.timestamp),
        ArtifactValue::Array(b.voters.iter().map(|v| ArtifactValue::Int(*v)).collect()),
        ArtifactValue::Array(b.signatures.iter().map(|s| ArtifactValue::Bytes(hex::decode(s).unwrap())).collect()),
    ]
}

pub fn refresh_tx(
    outpoint: TransactionOutpoint,
    prev: &State,
    next: &State,
    w: &Witness,
    b: &PriceBatch,
    covenant: Hash,
    value_in: u64,
    value_out: u64,
) -> Transaction {
    let acc_in = compile(prev, pubkeys_value(b));
    let acc_out = compile(next, pubkeys_value(b));
    let name = acc_in.contracts.keys().next().unwrap().clone();
    let mut sig = encode_contract_entry_sig_script(&acc_in, &name, "refresh", &refresh_args(w, b)).expect("sigscript");
    sig.extend(kaspa_txscript::script_builder::ScriptBuilder::new().add_data(&bytecode(&acc_in)).unwrap().drain());
    let input = TransactionInput::new_with_mass(outpoint, sig, 0, ComputeCommit::ComputeBudget(COMPUTE_BUDGET.into()));
    let output = TransactionOutput::with_covenant(
        value_out,
        kaspa_txscript::pay_to_script_hash_script(&bytecode(&acc_out)),
        Some(CovenantBinding::new(0, covenant)),
    );
    let mut tx = Transaction::new(1, vec![input], vec![output], 0, SUBNETWORK_ID_NATIVE, 0, vec![]);
    tx.set_mass(storage_mass_one_to_one(value_in, value_out));
    tx.finalize();
    tx
}

pub mod store {
    use super::State;
    use serde::{Deserialize, Serialize};
    use std::path::Path;

    #[derive(Serialize, Deserialize, Clone)]
    pub struct Saved {
        pub covenant_id: String,
        pub txid: String,
        pub index: u32,
        pub value: u64,
        pub state: State,
    }

    pub const PATH: &str = "out/accumulator.json";

    pub fn load() -> Saved {
        serde_json::from_str(&std::fs::read_to_string(Path::new(PATH)).expect("out/accumulator.json absent : lancer deploy")).unwrap()
    }

    pub fn save(s: &Saved) {
        std::fs::create_dir_all("out").unwrap();
        std::fs::write(PATH, serde_json::to_string_pretty(s).unwrap()).unwrap();
    }
}

pub fn load_batch() -> PriceBatch {
    serde_json::from_str(&std::fs::read_to_string("out/price_batch.json").expect("out/price_batch.json absent : lancer agents.oracle_service"))
        .unwrap()
}
