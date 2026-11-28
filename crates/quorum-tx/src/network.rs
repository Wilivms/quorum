use kaspa_addresses::{Address, Prefix};

pub const TN10_NETWORK_ID: &str = "testnet-10";
pub const EXPLORER_TX: &str = "https://tn10.kaspa.stream/transactions/";

pub fn require_testnet_address(address: &Address) -> Result<(), String> {
    if address.prefix == Prefix::Testnet {
        Ok(())
    } else {
        Err(format!("adresse refusée, préfixe {} au lieu de kaspatest", address.prefix))
    }
}

pub fn require_testnet10(network_id: &str) -> Result<(), String> {
    if network_id == TN10_NETWORK_ID {
        Ok(())
    } else {
        Err(format!("réseau refusé : {network_id}, seul {TN10_NETWORK_ID} est autorisé"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_le_mainnet() {
        let main = Address::new(Prefix::Mainnet, kaspa_addresses::Version::PubKey, &[1u8; 32]);
        assert!(require_testnet_address(&main).is_err());
        let test = Address::new(Prefix::Testnet, kaspa_addresses::Version::PubKey, &[1u8; 32]);
        assert!(require_testnet_address(&test).is_ok());
    }

    #[test]
    fn refuse_un_autre_reseau() {
        assert!(require_testnet10("mainnet").is_err());
        assert!(require_testnet10("testnet-11").is_err());
        assert!(require_testnet10("testnet-10").is_ok());
    }
}
