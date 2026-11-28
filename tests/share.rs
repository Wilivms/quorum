use kaspa_consensus_core::tx::{Transaction, TransactionId, TransactionOutpoint, UtxoEntry};
use quorum_tests::*;

const QSEN: [u8; 32] = [0x51; 32];

struct Tok {
    outpoint: TransactionOutpoint,
    state: ShareState,
}

fn alice() -> secp256k1::Keypair {
    keypair(11)
}

fn bob() -> secp256k1::Keypair {
    keypair(12)
}

async fn setup() -> (Env, Tok, Tok, Tok, VaultUtxo) {
    let reserve = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x61; 32]), 0), state: ShareState { amount: 1_000_000_000_000, owner: VAULT_COV, scheme: 4 } };
    let a = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x62; 32]), 0), state: ShareState { amount: 1000, owner: xonly(&alice()), scheme: 0 } };
    let b = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x63; 32]), 0), state: ShareState { amount: 500, owner: xonly(&bob()), scheme: 0 } };
    let vault = VaultUtxo { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x64; 32]), 0), value: 1_000_000_000 };
    let extra = vec![
        (reserve.outpoint, share_entry(&reserve.state, QSEN)),
        (a.outpoint, share_entry(&a.state, QSEN)),
        (b.outpoint, share_entry(&b.state, QSEN)),
        (vault.outpoint, vault_entry(&vault)),
    ];
    let e = env_extra(4, None, extra).await;
    (e, reserve, a, b, vault)
}

enum Auth<'a> {
    Leader(Option<&'a secp256k1::Keypair>, Vec<ShareState>),
    Delegator(Option<&'a secp256k1::Keypair>),
}

fn token_tx(inputs: Vec<(&Tok, Auth)>, outs: &[ShareState], with_vault: Option<&VaultUtxo>) -> Transaction {
    let mut ins = Vec::new();
    let mut entries: Vec<UtxoEntry> = Vec::new();
    for (t, _) in &inputs {
        ins.push((t.outpoint, vec![], 300u16));
        entries.push(share_entry(&t.state, QSEN));
    }
    let per = SHARE_UTXO_VALUE * inputs.len() as u64 / outs.len().max(1) as u64;
    let mut outputs: Vec<_> = outs.iter().map(|s| share_output(s, QSEN, 0, per)).collect();
    if let Some(v) = with_vault {
        ins.push((v.outpoint, spk_with_redeem(&vault_stub(), "receive", &[]), 10));
        entries.push(vault_entry(v));
        outputs.push(vault_continuation(v.value, (inputs.len()) as u16));
    }
    let mut tx = build(ins, entries.clone(), outputs);
    for (i, (t, auth)) in inputs.iter().enumerate() {
        let art = share_at(&t.state);
        let sig = |k: &Option<&secp256k1::Keypair>| k.map(|k| tx_signature(&tx, &entries, i, k)).unwrap_or_default();
        let script = match auth {
            Auth::Leader(k, next) => {
                let mut w = vec![0u8];
                w.extend(sig(k));
                spk_with_redeem(&art, "transfer", &transfer_args(next, w))
            }
            Auth::Delegator(k) => spk_with_redeem(&art, "transfer_delegator", &[silverscript_abi::ArtifactValue::Bytes(sig(k))]),
        };
        tx.inputs[i].signature_script = script;
    }
    tx.finalize();
    tx
}

fn st(amount: i64, k: &secp256k1::Keypair) -> ShareState {
    ShareState { amount, owner: xonly(k), scheme: 0 }
}

#[tokio::test]
async fn a_signed_transfer_conserves_the_amount() {
    let (mut e, _r, a, _b, _v) = setup().await;
    let outs = vec![st(400, &bob()), st(600, &alice())];
    let tx = token_tx(vec![(&a, Auth::Leader(Some(&alice()), outs.clone()))], &outs, None);
    e.mempool(&tx).expect("transfert signé");
    let st_ = e.mine(vec![tx]).await.unwrap();
    assert!(matches!(st_, kaspa_consensus_core::blockstatus::BlockStatus::StatusUTXOValid));
}

#[tokio::test]
async fn transfer_attacks_are_refused() {
    let (mut e, r, a, b, _v) = setup().await;
    let outs = vec![st(1000, &bob())];
    let t = token_tx(vec![(&a, Auth::Leader(None, outs.clone()))], &outs, None);
    refused(&mut e, t, "transfert sans signature").await;
    let t = token_tx(vec![(&a, Auth::Leader(Some(&bob()), outs.clone()))], &outs, None);
    refused(&mut e, t, "transfert signé par un autre").await;
    let more = vec![st(1001, &bob())];
    let t = token_tx(vec![(&a, Auth::Leader(Some(&alice()), more.clone()))], &more, None);
    refused(&mut e, t, "création de parts").await;
    let odd = vec![ShareState { amount: 1000, owner: xonly(&bob()), scheme: 1 }];
    let t = token_tx(vec![(&a, Auth::Leader(Some(&alice()), odd.clone()))], &odd, None);
    refused(&mut e, t, "schéma de propriétaire non pris en charge").await;
    let both = vec![st(1500, &alice())];
    let t = token_tx(vec![(&a, Auth::Leader(Some(&alice()), both.clone())), (&b, Auth::Delegator(None))], &both, None);
    refused(&mut e, t, "délégué sans signature").await;
    let minted = vec![ShareState { amount: r.state.amount - 50, ..r.state }, st(50, &alice())];
    let t = token_tx(vec![(&r, Auth::Leader(None, minted.clone()))], &minted, None);
    refused(&mut e, t, "réserve dépensée sans le coffre").await;
}

#[tokio::test]
async fn the_vault_releases_shares_from_its_reserve_and_two_owners_merge() {
    let (mut e, r, a, b, v) = setup().await;
    let minted = vec![ShareState { amount: r.state.amount - 50, ..r.state }, st(50, &alice())];
    let tx = token_tx(vec![(&r, Auth::Leader(None, minted.clone()))], &minted, Some(&v));
    e.mempool(&tx).expect("le coffre libère des parts de sa réserve");
    let both = vec![st(1500, &alice())];
    let tx = token_tx(vec![(&a, Auth::Leader(Some(&alice()), both.clone())), (&b, Auth::Delegator(Some(&bob())))], &both, None);
    e.mempool(&tx).expect("fusion signée par les deux propriétaires");
}
