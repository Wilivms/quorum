use quorum_keeper::tn10;
use quorum_tx::client::Tn10;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let keys = tn10::configure();
    let tn = Tn10::connect().await.expect("connexion TN10");
    match args.first().map(String::as_str) {
        Some("acc-deploy") => tn10::acc_deploy(&tn, &keys).await,
        Some("acc-refresh") => tn10::acc_refresh(&tn, &keys, args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30)).await,
        Some("vault-deploy") => tn10::vault_deploy(&tn, &keys, args[1].parse().unwrap(), args[2].parse().unwrap()).await,
        Some("write") => match tn10::write_unproven(&tn, &keys, args[1].parse().unwrap(), args.get(2).and_then(|s| s.parse().ok())).await {
            Ok(txid) => println!("accepté : {txid}"),
            Err(e) => println!("refusé par TN10 : {e}"),
        },
        Some("margin-call") => println!("{}", tn10::margin_call_attempt(&tn, &keys, args[1].parse().unwrap()).await),
        Some("settle") => tn10::settle(&tn, &keys).await,
        Some("address") => {
            let vars = quorum_tx::env::load(std::path::Path::new(".env"));
            println!("{}", quorum_tx::client::address_of(&quorum_tx::env::secret(&vars, &args[1]).unwrap()));
        }
        _ => eprintln!("usage : quorum acc-deploy | acc-refresh [n] | vault-deploy <senior KAS> <junior KAS> | write <unités-jours> | margin-call <1|2> | settle"),
    }
}
