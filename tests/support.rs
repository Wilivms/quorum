use kaspa_consensus::config::{Config, ConfigBuilder};
use kaspa_consensus::consensus::test_consensus::TestConsensus;
use kaspa_consensus::params::{ForkActivation, DEVNET_PARAMS};
use kaspa_consensus_core::api::ConsensusApi;
use kaspa_consensus_core::header::Header;
use kaspa_consensus_core::muhash::MuHashExtensions;
use kaspa_consensus_core::tx::{ScriptPublicKey, TransactionOutpoint, UtxoEntry};
use kaspa_hashes::Hash;
use kaspa_muhash::MuHash;
use quorum_tx::witness::{ChainBlock, MergedBlock};
use silverscript_abi::{encode_contract_entry_sig_script, ArtifactValue, SilAbiArtifact};
use silverscript_lang::compiler::{compile_to_sil_abi_artifact_with_options, CompileOptions};

pub const ACCUMULATOR_SOURCE: &str = include_str!("../contracts/accumulator.sil");

pub fn compile(source: &str, args: &[ArtifactValue]) -> SilAbiArtifact {
    compile_to_sil_abi_artifact_with_options(source, args, CompileOptions::default()).expect("compilation")
}

pub fn bytecode(a: &SilAbiArtifact) -> Vec<u8> {
    a.contracts.values().next().unwrap().compiled.bytecode.clone()
}

pub fn sigscript(a: &SilAbiArtifact, entry: &str, args: &[ArtifactValue]) -> Vec<u8> {
    let name = a.contracts.keys().next().unwrap().clone();
    encode_contract_entry_sig_script(a, &name, entry, args).expect("sigscript")
}

pub fn config_with(initial: &[(TransactionOutpoint, UtxoEntry)], finality: Option<u64>) -> Config {
    ConfigBuilder::new(DEVNET_PARAMS)
        .skip_proof_of_work()
        .edit_consensus_params(|params| {
            let mut ms = MuHash::new();
            initial.iter().for_each(|(o, u)| ms.add_utxo(o, u));
            params.genesis.utxo_commitment = ms.finalize();
            params.genesis.hash = Header::from(&params.genesis).hash;
            params.coinbase_maturity = 0;
            params.crescendo_activation = ForkActivation::always();
            if let Some(f) = finality {
                params.blockrate.finality_depth = f;
            }
        })
        .build()
}

pub fn start(config: &Config, initial: &[(TransactionOutpoint, UtxoEntry)]) -> TestConsensus {
    let consensus = TestConsensus::new(config);
    let mut ms = MuHash::new();
    consensus.append_imported_pruning_point_utxos(initial, &mut ms);
    consensus.import_pruning_point_utxo_set(config.genesis.hash, ms).unwrap();
    std::mem::forget(consensus.init());
    consensus
}

pub fn chain_block(consensus: &TestConsensus, hash: Hash) -> ChainBlock {
    let header = consensus.get_header(hash).unwrap();
    let gd = consensus.get_ghostdag_data(hash).unwrap();
    let parent = gd.selected_parent;
    let parent_header = consensus.get_header(parent).unwrap();
    let lane = consensus.seq_commit_lane_proof(hash, Hash::from_bytes([0; 32]));
    let merged = |h: Hash| MergedBlock {
        hash: h,
        blue_work_be: consensus.get_header(h).unwrap().blue_work.to_be_bytes(),
        coinbase_payload: consensus.get_block(h).unwrap().transactions[0].payload.clone(),
    };
    let others = gd.mergeset_blues.iter().chain(gd.mergeset_reds.iter()).filter(|h| **h != parent).map(|h| merged(*h)).collect();
    let mergeset = quorum_tx::witness::consensus_order(merged(parent), others);
    ChainBlock {
        hash,
        parent_commit: lane.parent_seq_commit,
        inactivity_shortcut: lane.inactivity_shortcut,
        lanes_root: lane.lanes_root,
        parent_timestamp: parent_header.timestamp,
        daa_score: header.daa_score,
        blue_score: header.blue_score,
        mergeset,
    }
}

pub fn script_public_key_of(a: &SilAbiArtifact) -> ScriptPublicKey {
    kaspa_txscript::pay_to_script_hash_script(&bytecode(a))
}

use kaspa_consensus_core::subnets::SUBNETWORK_ID_NATIVE;
use kaspa_consensus_core::tx::{
    ComputeCommit, CovenantBinding, Transaction, TransactionInput, TransactionOutput,
};
use quorum_tx::witness::Witness;

pub const COV: [u8; 32] = [7; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccState {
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

pub const LO_BYTES: i64 = 0;
pub const MS_PER_UNIT: i64 = 1;

thread_local! {
    static K100_CELL: std::cell::Cell<i64> = const { std::cell::Cell::new(1000) };
    static JUMP_WINDOW_CELL: std::cell::Cell<i64> = const { std::cell::Cell::new(1000) };
}

pub fn jump_window() -> i64 {
    JUMP_WINDOW_CELL.with(|c| c.get())
}

pub fn set_jump_window(v: i64) {
    JUMP_WINDOW_CELL.with(|c| c.set(v));
}

pub fn k100() -> i64 {
    K100_CELL.with(|c| c.get())
}

pub fn set_k100(v: i64) {
    K100_CELL.with(|c| c.set(v));
}

pub fn oracle_secrets() -> Vec<secp256k1::Keypair> {
    (1u8..=7).map(|i| secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, &[i; 32]).unwrap()).collect()
}

pub fn oracle_pubkey() -> ArtifactValue {
    ArtifactValue::Bytes(oracle_secrets()[0].x_only_public_key().0.serialize().to_vec())
}

pub fn state_args(s: &AccState) -> Vec<ArtifactValue> {
    let mut v: Vec<ArtifactValue> =
        [s.ts, s.work, s.blue_score, s.sum_dt, s.sum_h_dt, s.last_h, s.sum_p_dt, s.sum_hp_dt, s.last_price, LO_BYTES, MS_PER_UNIT, k100(), jump_window()]
            .into_iter()
            .map(ArtifactValue::Int)
            .collect();
    v.push(oracle_pubkey());
    v
}

pub fn price_message(price_ts: i64, price: i64) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut m = b"QRM1\x01tn10".to_vec();
    m.extend((price_ts as u64).to_le_bytes());
    m.push(1);
    m.extend(Sha256::digest(b"quorum-feed:KAS$"));
    m.extend([0u8; 8]);
    m.extend((price as u64).to_le_bytes());
    m
}

pub fn price_digest(price_ts: i64, price: i64) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(price_message(price_ts, price)).into()
}

pub fn sign_price(signer: usize, price_ts: i64, price: i64) -> ArtifactValue {
    let msg = secp256k1::Message::from_digest(price_digest(price_ts, price));
    ArtifactValue::Bytes(oracle_secrets()[signer].sign_schnorr(msg).as_ref().to_vec())
}

#[derive(Clone)]
pub struct PriceBatch {
    pub price: i64,
    pub price_ts: i64,
    pub signer: usize,
    pub signed_price: i64,
    pub signed_ts: i64,
}

impl PriceBatch {
    pub fn honest(price: i64, price_ts: i64) -> Self {
        Self { price, price_ts, signer: 0, signed_price: price, signed_ts: price_ts }
    }
}

pub fn acc_at(s: &AccState) -> SilAbiArtifact {
    compile(ACCUMULATOR_SOURCE, &state_args(s))
}

pub fn refresh_args(w: &Witness, p: &PriceBatch) -> Vec<ArtifactValue> {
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
        ArtifactValue::Int(p.price),
        ArtifactValue::Int(p.price_ts),
        sign_price(p.signer, p.signed_ts, p.signed_price),
    ]
}

pub fn push_data(data: &[u8]) -> Vec<u8> {
    kaspa_txscript::script_builder::ScriptBuilder::new().add_data(data).unwrap().drain()
}

pub fn expected_next(prev: &AccState, w: &Witness, subsidy: i64, work: i64, price: i64) -> AccState {
    let mut next = AccState { ts: w.ts as i64, work, blue_score: w.blue_score as i64, last_price: price, ..*prev };
    if prev.ts > 0 {
        let dt = (w.ts as i64 - prev.ts) / MS_PER_UNIT;
        let dw = work - prev.work;
        let h = (subsidy * k100() / 100) * dt / dw;
        next.sum_dt = prev.sum_dt + dt;
        next.sum_h_dt = prev.sum_h_dt + h * dt;
        next.last_h = h;
        next.sum_p_dt = prev.sum_p_dt + price * dt;
        next.sum_hp_dt = prev.sum_hp_dt + (price * (h / 1000) / 100_000) * dt;
    }
    next
}

pub fn continuation(next: &AccState, value: u64) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&acc_at(next)), Some(CovenantBinding::new(0, Hash::from_bytes(COV))))
}

pub fn refresh_tx(
    outpoint: TransactionOutpoint,
    prev: &AccState,
    next: &AccState,
    w: &Witness,
    p: &PriceBatch,
    value_in: u64,
    value_out: u64,
) -> Transaction {
    refresh_tx_with_outputs(outpoint, prev, w, p, value_in, vec![continuation(next, value_out)])
}

pub const FUNDER_VALUE: u64 = 50_000_000_000;

pub fn funder_outpoint() -> TransactionOutpoint {
    TransactionOutpoint::new(kaspa_consensus_core::tx::TransactionId::from_bytes([8; 32]), 0)
}

pub fn funder_entry() -> UtxoEntry {
    UtxoEntry::new(FUNDER_VALUE, ScriptPublicKey::from_vec(0, vec![0x51]), 0, false, None)
}

pub fn commit_storage_mass(tx: &mut Transaction, entries: Vec<UtxoEntry>) {
    use kaspa_consensus_core::mass::MassCalculator;
    use kaspa_consensus_core::tx::PopulatedTransaction;
    let calc = MassCalculator::new_with_consensus_params(&DEVNET_PARAMS);
    let m = calc.calc_contextual_masses(&PopulatedTransaction::new(tx, entries)).expect("masse").storage_mass;
    tx.set_mass(m);
}

pub fn acc_entry(prev: &AccState, value: u64) -> UtxoEntry {
    UtxoEntry::new(value, script_public_key_of(&acc_at(prev)), 0, false, Some(Hash::from_bytes(COV)))
}

pub fn refresh_tx_with_outputs(
    outpoint: TransactionOutpoint,
    prev: &AccState,
    w: &Witness,
    p: &PriceBatch,
    value_in: u64,
    outputs: Vec<TransactionOutput>,
) -> Transaction {
    let sig = refresh_sigscript(prev, w, p);
    refresh_tx_full(outpoint, prev, sig, value_in, outputs, false)
}

pub fn refresh_tx_full(
    outpoint: TransactionOutpoint,
    prev: &AccState,
    sig: Vec<u8>,
    value_in: u64,
    outputs: Vec<TransactionOutput>,
    with_funder: bool,
) -> Transaction {
    let mut inputs = vec![TransactionInput::new_with_mass(outpoint, sig, 0, ComputeCommit::ComputeBudget(500.into()))];
    let mut entries = vec![acc_entry(prev, value_in)];
    if with_funder {
        inputs.push(TransactionInput::new_with_mass(funder_outpoint(), vec![], 0, ComputeCommit::ComputeBudget(1.into())));
        entries.push(funder_entry());
    }
    let mut tx = Transaction::new(1, inputs, outputs, 0, SUBNETWORK_ID_NATIVE, 0, vec![]);
    commit_storage_mass(&mut tx, entries);
    tx.finalize();
    tx
}

pub fn refresh_sigscript(prev: &AccState, w: &Witness, p: &PriceBatch) -> Vec<u8> {
    let acc_in = acc_at(prev);
    let mut sig = sigscript(&acc_in, "refresh", &refresh_args(w, p));
    sig.extend(push_data(&bytecode(&acc_in)));
    sig
}
