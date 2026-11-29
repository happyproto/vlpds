//! cavu: accounts whose `#atproto_kem` key the Spaces alpha patches stored
//! (`kem_key`: `{wrapped, pubkey, published}`) keep that key under upstream's
//! fields at the backfill: no new key, no PLC op for a published one, and an
//! unpublished one is published.

use crate::common::*;
use std::sync::Arc;
use vlatproto::crypto::Keypair;
use vlpds::kem_backfill::{backfill_account, Outcome, LEGACY_KEM_KEY};
use vlpds::plc::mock::MockPlc;

/// Rewrites `did`'s account as the alpha patches stored it.
async fn as_legacy(s: &TestServer, did: &str, published: bool) -> (String, String) {
    let a = s.app.account(did).await.ok().unwrap();
    let (w, pk) = (a.wrapped_kem_key.clone().unwrap(), a.kem_pubkey.clone().unwrap());
    let row = json!({"wrapped": w, "pubkey": pk, "published": published});
    s.app
        .mutate_account(did, false, false, false, move |a| {
            a.wrapped_kem_key = None;
            a.kem_pubkey = None;
            a.extra.insert(LEGACY_KEM_KEY.into(), row.clone());
            Ok(true)
        })
        .await
        .ok()
        .unwrap();
    s.app.secrets.forget(did);
    (w, pk)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_alpha_patches_kem_key_is_kept() {
    let plc = MockPlc::start().await;
    let rot = Arc::new(Keypair::generate());
    let (url, r) = (plc.url.clone(), rot.clone());
    let s = TestServer::spawn_with(move |c| {
        use_plc(c, url, r);
        c.spaces = true;
    })
    .await;

    // published: moved as it is, nothing sent to the directory
    let a = s.create_account("kemleg").await;
    let (w, pk) = as_legacy(&s, &a.did, true).await;
    let ops = plc.ops(&a.did).len();
    assert_eq!(backfill_account(&s.app, &a.did).await.ok().unwrap(), Outcome::Skipped);
    let acct = s.app.account(&a.did).await.ok().unwrap();
    assert_eq!((acct.wrapped_kem_key.as_deref(), acct.kem_pubkey.as_deref()), (Some(w.as_str()), Some(pk.as_str())));
    assert!(acct.extra.get(LEGACY_KEM_KEY).is_none());
    assert_eq!(plc.ops(&a.did).len(), ops);
    let key = s.app.secrets.account_kem_key(&acct).await.unwrap().expect("unwraps");
    assert_eq!(vlpds::secrets::kem_multibase(&key.public_key()), pk);
    // and done: a second pass leaves it
    assert_eq!(backfill_account(&s.app, &a.did).await.ok().unwrap(), Outcome::Skipped);

    // not yet published (the patches retried): published now, same key
    let b = s.create_account("kemleg2").await;
    // the directory listed it from creation: drop it there first
    let last = plc.last_op(&b.did).unwrap();
    let server = vlpds::plc::Plc::new(&plc.url, rot.clone(), None);
    let op = server
        .update_op(&last, |m| {
            m["verificationMethods"].as_object_mut().unwrap().remove("atproto_kem");
            Ok(())
        })
        .unwrap();
    server.client.send(&b.did, &op, "submit").await.unwrap();
    let (_, pk) = as_legacy(&s, &b.did, false).await;
    assert_eq!(backfill_account(&s.app, &b.did).await.ok().unwrap(), Outcome::Skipped);
    assert_eq!(plc.data(&b.did).unwrap()["verificationMethods"]["atproto_kem"], json!(format!("did:key:{pk}")));
    assert_eq!(s.app.account(&b.did).await.ok().unwrap().kem_pubkey.as_deref(), Some(pk.as_str()));
}
