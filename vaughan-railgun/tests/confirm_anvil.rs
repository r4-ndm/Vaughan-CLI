//! `confirm::check` against a real local chain (anvil): pending, then
//! 0..5 confirmations, then ready at 6. Needs anvil on PATH, so it's ignored
//! by default (the railgun CI job has no foundry); run with `--ignored`.
#![cfg(feature = "enabled")]

#[path = "../../test-support/anvil.rs"]
mod anvil_support;

use alloy::network::TransactionBuilder;
use alloy::primitives::{Address, B256, U256};
use alloy::providers::Provider;
use alloy::rpc::types::TransactionRequest;
use vaughan_railgun::confirm::{check, mined_block, needed, Wait};

async fn mine_one<P: Provider>(provider: &P) {
    let _: serde_json::Value = provider
        .raw_request("anvil_mine".into(), (1,))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs anvil (foundry) on PATH; not in the railgun CI job"]
async fn follows_a_real_transaction() {
    let (mut anvil, port) = anvil_support::spawn_on_free_port(
        std::process::Command::new("anvil"),
        std::time::Duration::from_secs(10),
    )
    .unwrap();
    let provider = vaughan_railgun::scan::connect(&format!("http://127.0.0.1:{port}")).unwrap();
    let from = provider.get_accounts().await.unwrap()[0];

    // An unknown hash is pending, not an error.
    assert_eq!(
        check(&provider, B256::repeat_byte(1)).await.unwrap(),
        Wait::Pending
    );

    let tx = TransactionRequest::default()
        .with_from(from)
        .with_to(Address::repeat_byte(2))
        .with_value(U256::from(1u8));
    let sent = *provider.send_transaction(tx).await.unwrap().tx_hash();
    let block = mined_block(&provider, sent).await.unwrap().unwrap();
    assert_eq!(
        check(&provider, sent).await.unwrap(),
        Wait::Confirming { block, so_far: 0 }
    );
    for n in 1..needed() {
        mine_one(&provider).await;
        assert_eq!(
            check(&provider, sent).await.unwrap(),
            Wait::Confirming { block, so_far: n }
        );
    }
    mine_one(&provider).await;
    assert_eq!(check(&provider, sent).await.unwrap(), Wait::Ready);

    anvil.kill().ok();
    anvil.wait().ok();
}
