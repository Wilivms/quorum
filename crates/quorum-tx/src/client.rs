use crate::network::{require_testnet10, require_testnet_address};
use kaspa_addresses::{Address, Prefix, Version};
use kaspa_consensus_core::{
    network::{NetworkId, NetworkType},
    sign::sign,
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{
        ComputeCommit, SignableTransaction, Transaction, TransactionInput,
        TransactionOutpoint, TransactionOutput, UtxoEntry,
    },
};
use kaspa_rpc_core::{api::rpc::RpcApi, RpcTransaction};
use kaspa_txscript::pay_to_address_script;
use kaspa_wrpc_client::{client::ConnectOptions, prelude::Resolver, KaspaRpcClient, WrpcEncoding};
use secp256k1::{Keypair, Secp256k1, SecretKey};
use std::time::Duration;

pub const TN10_WRPC: &str = "wss://photon-10.kaspa.red/kaspa/testnet-10/wrpc/borsh";
pub const FEE_PER_GRAM: u64 = 100;

pub struct Tn10 {
    pub rpc: KaspaRpcClient,
}

pub fn keypair(secret: &[u8; 32]) -> Keypair {
    Keypair::from_secret_key(&Secp256k1::new(), &SecretKey::from_slice(secret).unwrap())
}

pub fn address_of(secret: &[u8; 32]) -> Address {
    let (x, _) = keypair(secret).x_only_public_key();
    Address::new(Prefix::Testnet, Version::PubKey, &x.serialize())
}

impl Tn10 {
    pub async fn connect() -> Result<Self, String> {
        let url = std::env::var("TN10_WRPC").ok();
        let network = NetworkId::with_suffix(NetworkType::Testnet, 10);
        let rpc = KaspaRpcClient::new(WrpcEncoding::Borsh, url.as_deref(), if url.is_some() { None } else { Some(Resolver::default()) }, Some(network), None)
            .map_err(|e| e.to_string())?;
        let opts = ConnectOptions {
            block_async_connect: true,
            connect_timeout: Some(Duration::from_secs(15)),
            ..Default::default()
        };
        eprintln!("connexion wRPC");
        rpc.connect(Some(opts)).await.map_err(|e| e.to_string())?;
        eprintln!("connecté");
        let info = rpc.get_server_info().await.map_err(|e| e.to_string())?;
        let id = info.network_id.to_string();
        require_testnet10(&id)?;
        if !info.is_synced {
            return Err("le nœud n'est pas synchronisé".into());
        }
        Ok(Self { rpc })
    }

    pub async fn utxos(&self, address: &Address) -> Result<Vec<(TransactionOutpoint, UtxoEntry)>, String> {
        require_testnet_address(address)?;
        let entries = self.rpc.get_utxos_by_addresses(vec![address.clone()]).await.map_err(|e| e.to_string())?;
        Ok(entries
            .into_iter()
            .map(|e| {
                (
                    TransactionOutpoint::new(e.outpoint.transaction_id, e.outpoint.index),
                    UtxoEntry::new(
                        e.utxo_entry.amount,
                        e.utxo_entry.script_public_key,
                        e.utxo_entry.block_daa_score,
                        e.utxo_entry.is_coinbase,
                        e.utxo_entry.covenant_id,
                    ),
                )
            })
            .collect())
    }

    pub async fn submit(&self, signed: &SignableTransaction) -> Result<String, String> {
        let id = self
            .rpc
            .submit_transaction(RpcTransaction::from(&signed.tx), false)
            .await
            .map_err(|e| e.to_string())?;
        Ok(id.to_string())
    }
}

pub fn build_payload_tx(
    secret: &[u8; 32],
    funding: (TransactionOutpoint, UtxoEntry),
    outputs: Vec<(Address, u64)>,
    fee: u64,
    payload: Vec<u8>,
) -> Result<SignableTransaction, String> {
    for (a, _) in &outputs {
        require_testnet_address(a)?;
    }
    let (outpoint, entry) = funding;
    let spent: u64 = outputs.iter().map(|(_, v)| *v).sum::<u64>() + fee;
    if entry.amount < spent {
        return Err("UTXO insuffisant".into());
    }
    let mut outs: Vec<TransactionOutput> =
        outputs.iter().map(|(a, v)| TransactionOutput::new(*v, pay_to_address_script(a))).collect();
    let change = entry.amount - spent;
    if change > 0 {
        outs.push(TransactionOutput::new(change, pay_to_address_script(&address_of(secret))));
    }
    let input = TransactionInput::new_with_mass(outpoint, vec![], 0, ComputeCommit::ComputeBudget(10.into()));
    let tx = Transaction::new(1, vec![input], outs, 0, SUBNETWORK_ID_NATIVE, 0, payload);
    let signable = SignableTransaction::with_entries(tx, vec![entry]);
    Ok(sign(signable, keypair(secret)))
}

impl Tn10 {
    pub async fn submit_raw(&self, tx: &Transaction) -> Result<String, String> {
        let id = self.rpc.submit_transaction(RpcTransaction::from(tx), false).await.map_err(|e| e.to_string())?;
        Ok(id.to_string())
    }
}
