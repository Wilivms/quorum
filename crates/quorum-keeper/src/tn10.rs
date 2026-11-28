use crate::chain;
use crate::deployment::{self as dep, Deployment, Utxo};
use kaspa_consensus_core::hashing::covenant_id::covenant_id;
use kaspa_consensus_core::tx::{CovenantBinding, Transaction, TransactionOutpoint, TransactionOutput, UtxoEntry};
use kaspa_hashes::Hash;
use kaspa_rpc_core::api::rpc::RpcApi;
use quorum_tests as q;
use quorum_tx::client::{address_of, Tn10};
use quorum_tx::{env, ledger, witness};
use serde::Deserialize;
use silverscript_abi::ArtifactValue;
use std::path::Path;
use std::str::FromStr;

pub const LO_BYTES: i64 = 2;
pub const MS_PER_UNIT: i64 = 1000;
pub const K100: i64 = 1318359;
pub const JUMP_WINDOW: i64 = 3600;
pub const CP_PERIOD: i64 = 600;
pub const KAS: u64 = 100_000_000;
pub const FEE: u64 = 30_000_000;

pub const POLICY: q::VaultPolicy = q::VaultPolicy { floor_bps: 8000, cap_bps: 11540, tenor: 180, window: 60, pause_pct: 15, unproven_cap: 10 };

pub struct Keys {
    pub deployer: [u8; 32],
    pub miner: [u8; 32],
    pub keeper: [u8; 32],
    pub oracle: [u8; 32],
}

pub fn xonly_of(secret: &[u8; 32]) -> [u8; 32] {
    secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, secret).unwrap().x_only_public_key().0.serialize()
}

pub fn keypair(secret: &[u8; 32]) -> secp256k1::Keypair {
    secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, secret).unwrap()
}

pub fn configure() -> Keys {
    let vars = env::load(Path::new(".env"));
    let k = |n: &str| env::secret(&vars, n).unwrap();
    let keys = Keys { deployer: k("DEPLOYER_KEY"), miner: k("MINER_KEY"), keeper: k("KEEPER_KEY"), oracle: k("ORACLE_KEY_1") };
    q::set_k100(K100);
    q::set_jump_window(JUMP_WINDOW);
    q::set_cp_period(CP_PERIOD);
    let d = dep::load();
    let cov = |u: &Option<Utxo>| u.as_ref().map(|u| hex::decode(&u.cov).unwrap().try_into().unwrap()).unwrap_or([0u8; 32]);
    q::set_net(q::Net {
        lo_bytes: LO_BYTES,
        ms_per_unit: MS_PER_UNIT,
        acc_cov: cov(&d.acc),
        vault_cov: cov(&d.vault),
        oracle: Some(xonly_of(&keys.oracle)),
        deployer: Some(xonly_of(&keys.deployer)),
        miner: Some(xonly_of(&keys.miner)),
    });
    keys
}

#[derive(Deserialize)]
pub struct Batch {
    pub price_e8: i64,
    pub timestamp: i64,
    pub start: i64,
    pub signature: String,
}

pub fn load_batch() -> Batch {
    serde_json::from_str(&std::fs::read_to_string("out/price_batch.json").expect("lancer agents.oracle_service")).unwrap()
}

fn p2pk_sig(sig65: Vec<u8>) -> Vec<u8> {
    let mut s = vec![65u8];
    s.extend(sig65);
    s
}

pub struct Payer {
    pub secret: [u8; 32],
    pub outpoint: TransactionOutpoint,
    pub entry: UtxoEntry,
}

pub async fn payer(tn: &Tn10, secret: [u8; 32]) -> Payer {
    let (outpoint, entry) = tn.utxos(&address_of(&secret)).await.unwrap().into_iter().max_by_key(|(_, e)| e.amount).expect("clé sans UTXO");
    Payer { secret, outpoint, entry }
}

fn payer_change(p: &Payer, spend: u64) -> TransactionOutput {
    TransactionOutput::new(p.entry.amount - spend, kaspa_txscript::pay_to_address_script(&address_of(&p.secret)))
}

pub fn finish(mut tx: Transaction, entries: &[UtxoEntry], signers: &[(usize, [u8; 32])]) -> Transaction {
    for (idx, secret) in signers {
        let sig = q::tx_signature(&tx, entries, *idx, &keypair(secret));
        tx.inputs[*idx].signature_script = p2pk_sig(sig);
    }
    tx.finalize();
    tx
}

pub async fn send(tn: &Tn10, tx: &Transaction, purpose: &str, amount: u64) -> String {
    let txid = tn.submit_raw(tx).await.unwrap_or_else(|e| panic!("{purpose} : {e}"));
    ledger::record(Path::new("out/testnet_txids.json"), &txid, purpose, amount).unwrap();
    println!("{purpose} : {txid}");
    txid
}

fn utxo(txid: &str, index: u32, value: u64, cov: Hash) -> Utxo {
    Utxo { txid: txid.to_string(), index, value, cov: hex::encode(cov.as_bytes()) }
}

fn outpoint(u: &Utxo) -> TransactionOutpoint {
    TransactionOutpoint::new(Hash::from_str(&u.txid).unwrap(), u.index)
}

fn cov_of(u: &Utxo) -> Hash {
    Hash::from_bytes(hex::decode(&u.cov).unwrap().try_into().unwrap())
}

async fn genesis(tn: &Tn10, funder: [u8; 32], spk: kaspa_consensus_core::tx::ScriptPublicKey, value: u64, purpose: &str) -> Utxo {
    let p = payer(tn, funder).await;
    let mut out = TransactionOutput::new(value, spk);
    let cov = covenant_id(p.outpoint, std::iter::once((0u32, &out)));
    out.covenant = Some(CovenantBinding::new(0, cov));
    let entries = vec![p.entry.clone()];
    let tx = q::build(vec![(p.outpoint, vec![], 10)], entries.clone(), vec![out, payer_change(&p, value + FEE)]);
    let tx = finish(tx, &entries, &[(0, p.secret)]);
    let txid = send(tn, &tx, purpose, value).await;
    utxo(&txid, 0, value, cov)
}

pub async fn acc_deploy(tn: &Tn10, keys: &Keys) {
    let spk = q::script_public_key_of(&q::acc_at(&q::START));
    let u = genesis(tn, keys.deployer, spk, 10 * KAS, "création de l'accumulateur révisé (genèse, 10 KAS)").await;
    let mut d = dep::load();
    d.acc = Some(u);
    d.acc_state = Some(dep::acc_to(&q::START));
    dep::save(&d);
}

pub async fn acc_refresh(tn: &Tn10, keys: &Keys, behind: u64) {
    let mut d = dep::load();
    let acc_u = d.acc.clone().expect("accumulateur absent");
    let prev = dep::acc_from(d.acc_state.as_ref().unwrap());
    let batch = load_batch();
    let x = chain::pick_chain_block(tn, behind).await.unwrap();
    let cb = chain::chain_block(tn, x).await.unwrap();
    let w = witness::build(&cb, 0, LO_BYTES as usize);
    let header = tn.rpc.get_block(x, false).await.unwrap().header.accepted_id_merkle_root;
    assert_eq!(w.expected_commit, header, "commitment recalculée différente du bloc");
    let subsidy = i64::from_le_bytes(w.payload[8..16].try_into().unwrap());
    let mut work = 0i64;
    for b in &w.work_hi {
        work = work * 256 + *b as i64;
    }
    let mut next = q::expected_next(&prev, &w, subsidy, work, batch.price_e8);
    next.last_price_end = batch.timestamp;
    let pb = q::PriceBatch { signature: Some(hex::decode(&batch.signature).unwrap()), start: Some(batch.start), ..q::PriceBatch::honest(batch.price_e8, batch.timestamp) };
    let p = payer(tn, keys.keeper).await;
    let entries = vec![q::acc_entry(&prev, acc_u.value), p.entry.clone()];
    let tx = q::build(
        vec![(outpoint(&acc_u), q::refresh_sigscript(&prev, &w, &pb), 500), (p.outpoint, vec![], 10)],
        entries.clone(),
        vec![q::acc_continuation(&next, acc_u.value, 0), payer_change(&p, FEE)],
    );
    let tx = finish(tx, &entries, &[(1, p.secret)]);
    let txid = send(tn, &tx, &format!("relevé de l'accumulateur révisé au bloc {x} (blue_score {})", cb.blue_score), acc_u.value).await;
    d.acc = Some(utxo(&txid, 0, acc_u.value, cov_of(&acc_u)));
    d.acc_state = Some(dep::acc_to(&next));
    dep::save(&d);
    println!("état {next:?}");
}

fn vault_entry(u: &Utxo, s: &q::VaultState) -> UtxoEntry {
    UtxoEntry::new(u.value, q::script_public_key_of(&q::vault_real(s, &POLICY)), 0, false, Some(cov_of(u)))
}

fn vault_out(s: &q::VaultState, value: u64, auth: u16, cov: Hash) -> TransactionOutput {
    TransactionOutput::with_covenant(value, q::script_public_key_of(&q::vault_real(s, &POLICY)), Some(CovenantBinding::new(auth, cov)))
}

pub async fn vault_deploy(tn: &Tn10, keys: &Keys, senior: u64, junior: u64) {
    let initial = q::VaultState {
        senior_principal: (senior * KAS) as i64,
        junior_principal: (junior * KAS) as i64,
        senior_shares: (senior * KAS) as i64,
        junior_shares: (junior * KAS) as i64,
        exposure: 0,
        qsen_cov: [0; 32],
        qjun_cov: [0; 32],
        unproven_open: 0,
    };
    let value = (senior + junior) * KAS;
    let spk = q::script_public_key_of(&q::vault_real(&initial, &POLICY));
    let v = genesis(tn, keys.deployer, spk, value, "création du coffre (genèse ; principal senior et junior du protocole)").await;
    let vault_cov = cov_of(&v);
    let mut n = q::net();
    n.vault_cov = vault_cov.as_bytes();
    q::set_net(n);
    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
    let reserve = q::ShareState { amount: 1_000_000_000 * KAS as i64, owner: vault_cov.as_bytes(), scheme: 4 };
    let sen = genesis(tn, keys.deployer, q::script_public_key_of(&q::share_at(&reserve)), q::SHARE_UTXO_VALUE, "création de la réserve qSEN (KCC-20, propriétaire : le coffre)").await;
    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
    let jun = genesis(tn, keys.deployer, q::script_public_key_of(&q::share_at(&reserve)), q::SHARE_UTXO_VALUE, "création de la réserve qJUN (KCC-20, propriétaire : le coffre)").await;
    tokio::time::sleep(std::time::Duration::from_secs(15)).await;

    let next = q::VaultState { qsen_cov: cov_of(&sen).as_bytes(), qjun_cov: cov_of(&jun).as_bytes(), ..initial };
    let p = payer(tn, keys.deployer).await;
    let entries = vec![
        vault_entry(&v, &initial),
        q::share_entry(&reserve, cov_of(&sen).as_bytes()),
        q::share_entry(&reserve, cov_of(&jun).as_bytes()),
        p.entry.clone(),
    ];
    let tx = q::build(
        vec![(outpoint(&v), vec![], 300), (outpoint(&sen), vec![], 300), (outpoint(&jun), vec![], 300), (p.outpoint, vec![], 10)],
        entries.clone(),
        vec![
            vault_out(&next, value, 0, vault_cov),
            q::share_output(&reserve, cov_of(&sen).as_bytes(), 1, q::SHARE_UTXO_VALUE),
            q::share_output(&reserve, cov_of(&jun).as_bytes(), 2, q::SHARE_UTXO_VALUE),
            payer_change(&p, FEE),
        ],
    );
    let mut tx = tx;
    let sig = q::tx_signature(&tx, &entries, 0, &keypair(&keys.deployer));
    tx.inputs[0].signature_script = q::spk_with_redeem(&q::vault_real(&initial, &POLICY), "init", &[ArtifactValue::Int(1), ArtifactValue::Int(2), ArtifactValue::Bytes(sig)]);
    tx.inputs[1].signature_script = q::spk_with_redeem(&q::share_at(&reserve), "transfer", &q::transfer_args(&[reserve], vec![0u8]));
    tx.inputs[2].signature_script = q::spk_with_redeem(&q::share_at(&reserve), "transfer", &q::transfer_args(&[reserve], vec![0u8]));
    let tx = finish(tx, &entries, &[(3, p.secret)]);
    let txid = send(tn, &tx, "initialisation du coffre : il apprend ses jetons qSEN et qJUN (signature du déployeur)", value).await;
    let mut d = dep::load();
    d.vault = Some(utxo(&txid, 0, value, vault_cov));
    d.vault_state = Some(dep::vault_to(&next));
    d.sen_reserve = Some((utxo(&txid, 1, q::SHARE_UTXO_VALUE, cov_of(&sen)), reserve.amount));
    d.jun_reserve = Some((utxo(&txid, 2, q::SHARE_UTXO_VALUE, cov_of(&jun)), reserve.amount));
    dep::save(&d);
}

pub async fn write_unproven(tn: &Tn10, keys: &Keys, notional: i64, floor_bps: Option<i64>) -> Result<String, String> {
    let mut d = dep::load();
    let acc_u = d.acc.clone().unwrap();
    let acc = dep::acc_from(d.acc_state.as_ref().unwrap());
    let v = d.vault.clone().unwrap();
    let vs = dep::vault_from(d.vault_state.as_ref().unwrap());
    let revenue = notional * acc.last_h;
    let put_coll = revenue * 6000 / 10000;
    let call_coll = revenue * 4000 / 10000;
    let base = q::spot_hp(&acc) * 9715 / 10000;
    let mut terms = q::Terms::written_at(&acc, notional, base * floor_bps.unwrap_or(POLICY.floor_bps) / 10000, base * POLICY.cap_bps / 10000, POLICY.tenor, put_coll);
    terms.window = POLICY.window;
    terms.proven = 0;
    let p = payer(tn, keys.miner).await;
    let mut collar_out = TransactionOutput::new((put_coll + call_coll) as u64, q::script_public_key_of(&q::collar_at(&terms)));
    let collar_cov = covenant_id(p.outpoint, std::iter::once((2u32, &collar_out)));
    collar_out.covenant = Some(CovenantBinding::new(2, collar_cov));
    let next = q::VaultState { exposure: vs.exposure + put_coll, unproven_open: vs.unproven_open + notional, ..vs };
    let (pre, suf) = q::template_bytes(&q::collar_at(&q::any_terms()));
    let args = vec![
        ArtifactValue::Int(1),
        ArtifactValue::Int(-1),
        ArtifactValue::Int(2),
        ArtifactValue::Int(notional),
        ArtifactValue::Bytes(xonly_of(&keys.miner).to_vec()),
        ArtifactValue::Bytes(pre),
        ArtifactValue::Bytes(suf),
        ArtifactValue::Bytes(vec![0; 32]),
        ArtifactValue::Int(0),
        ArtifactValue::Int(0),
        ArtifactValue::Int(0),
        ArtifactValue::Bytes(vec![]),
        ArtifactValue::Bytes(vec![]),
    ];
    let entries = vec![vault_entry(&v, &vs), q::acc_entry(&acc, acc_u.value), p.entry.clone()];
    let tx = q::build(
        vec![
            (outpoint(&v), q::spk_with_redeem(&q::vault_real(&vs, &POLICY), "write", &args), 500),
            (outpoint(&acc_u), q::observe_sigscript(&acc), 50),
            (p.outpoint, vec![], 10),
        ],
        entries.clone(),
        vec![
            vault_out(&next, v.value - put_coll as u64, 0, cov_of(&v)),
            q::acc_continuation(&acc, acc_u.value, 1),
            collar_out,
            payer_change(&p, (call_coll as u64) + FEE),
        ],
    );
    let tx = finish(tx, &entries, &[(2, p.secret)]);
    let txid = tn.submit_raw(&tx).await?;
    ledger::record(Path::new("out/testnet_txids.json"), &txid, &format!("écriture d'un collar par le coffre (mineur sans preuve, {notional} unités-jours, put {} KAS, call {} KAS)", put_coll as f64 / 1e8, call_coll as f64 / 1e8), (put_coll + call_coll) as u64).unwrap();
    d.vault = Some(utxo(&txid, 0, v.value - put_coll as u64, cov_of(&v)));
    d.vault_state = Some(dep::vault_to(&next));
    d.acc = Some(utxo(&txid, 1, acc_u.value, cov_of(&acc_u)));
    d.collar = Some(utxo(&txid, 2, (put_coll + call_coll) as u64, collar_cov));
    d.collar_terms = Some(dep::terms_to(&terms));
    dep::save(&d);
    println!("termes {terms:?}");
    Ok(txid)
}

pub async fn margin_call_attempt(tn: &Tn10, keys: &Keys, side: i64) -> String {
    let d = dep::load();
    let acc_u = d.acc.clone().unwrap();
    let acc = dep::acc_from(d.acc_state.as_ref().unwrap());
    let c = d.collar.clone().unwrap();
    let terms = dep::terms_from(&d.collar_terms.unwrap());
    let (_, _, elapsed) = q::avg(&acc, &terms);
    let called = q::Terms { called_at: elapsed, called_side: side, ..terms };
    let cu = q::CollarUtxo { cov: cov_of(&c), outpoint: outpoint(&c), terms, value: c.value };
    let p = payer(tn, keys.keeper).await;
    let entries = vec![q::acc_entry(&acc, acc_u.value), q::collar_entry(&cu), p.entry.clone()];
    let tx = q::build(
        vec![
            (outpoint(&acc_u), q::observe_sigscript(&acc), 50),
            (outpoint(&c), q::spk_with_redeem(&q::collar_at(&terms), "marginCall", &[ArtifactValue::Int(0), ArtifactValue::Int(side)]), 200),
            (p.outpoint, vec![], 10),
        ],
        entries.clone(),
        vec![q::acc_continuation(&acc, acc_u.value, 0), q::collar_continuation(&called, c.value, 1, cov_of(&c)), payer_change(&p, FEE)],
    );
    let tx = finish(tx, &entries, &[(2, p.secret)]);
    match tn.submit_raw(&tx).await {
        Ok(txid) => {
            ledger::record(Path::new("out/testnet_txids.json"), &txid, "appel de marge", c.value).unwrap();
            format!("accepté : {txid}")
        }
        Err(e) => format!("refusé par TN10 : {e}"),
    }
}

pub async fn settle(tn: &Tn10, keys: &Keys) {
    let mut d = dep::load();
    let acc_u = d.acc.clone().unwrap();
    let acc = dep::acc_from(d.acc_state.as_ref().unwrap());
    let v = d.vault.clone().unwrap();
    let vs = dep::vault_from(d.vault_state.as_ref().unwrap());
    let c = d.collar.clone().unwrap();
    let terms = dep::terms_from(&d.collar_terms.unwrap());
    let cu = q::CollarUtxo { cov: cov_of(&c), outpoint: outpoint(&c), terms, value: c.value };
    let (hp, price, elapsed) = q::avg(&acc, &terms);
    assert!(elapsed >= terms.tenor, "échéance pas atteinte : {elapsed} s sur {}", terms.tenor);
    let (put, call) = q::raw_legs(&terms, hp, price);
    let (to_miner, to_vault) = q::split(&terms, c.value as i64, put, call);
    let released = q::VaultState { exposure: vs.exposure - terms.put_coll, unproven_open: (vs.unproven_open - terms.notional).max(0), ..vs };
    let p = payer(tn, keys.keeper).await;
    let entries = vec![q::acc_entry(&acc, acc_u.value), q::collar_entry(&cu), vault_entry(&v, &vs), p.entry.clone()];
    let mut outputs = vec![q::acc_continuation(&acc, acc_u.value, 0), vault_out(&released, v.value + to_vault as u64, 2, cov_of(&v))];
    if to_miner > 0 {
        outputs.push(q::miner_output(to_miner as u64));
    }
    outputs.push(payer_change(&p, FEE));
    let tx = q::build(
        vec![
            (outpoint(&acc_u), q::observe_sigscript(&acc), 50),
            (outpoint(&c), q::spk_with_redeem(&q::collar_at(&terms), "settle", &[ArtifactValue::Int(0), ArtifactValue::Int(2), ArtifactValue::Int(2)]), 200),
            (outpoint(&v), q::spk_with_redeem(&q::vault_real(&vs, &POLICY), "receive", &[ArtifactValue::Int(1)]), 300),
            (p.outpoint, vec![], 10),
        ],
        entries.clone(),
        outputs,
    );
    let tx = finish(tx, &entries, &[(3, p.secret)]);
    let txid = send(
        tn,
        &tx,
        &format!("règlement du collar sans signature du perdant (période {elapsed} s, hashprice moyen {hp}, prix moyen {price} ; mineur {} KAS, coffre {} KAS)", to_miner as f64 / 1e8, to_vault as f64 / 1e8),
        c.value,
    )
    .await;
    d.acc = Some(utxo(&txid, 0, acc_u.value, cov_of(&acc_u)));
    d.vault = Some(utxo(&txid, 1, v.value + to_vault as u64, cov_of(&v)));
    d.vault_state = Some(dep::vault_to(&released));
    d.collar = None;
    d.collar_terms = None;
    dep::save(&d);
}
