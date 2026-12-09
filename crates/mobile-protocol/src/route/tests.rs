use super::*;
use serde_json::json;

fn grant(origin: &str, expires: i64) -> Grant {
    Grant {
        relay_origin: origin.to_owned(),
        cid: "cid".to_owned(),
        salt: "salt".to_owned(),
        expires,
    }
}

#[test]
fn origins_follow_the_desktops_rules() {
    for ok in [
        "https://relay.example",
        "https://relay.example:8443",
        "https://[2001:db8::1]:443",
        "http://localhost:9000",
        "http://127.0.0.1:9000",
        "http://[::1]:9000",
    ] {
        assert!(valid_origin(ok), "{ok}");
    }
    for bad in [
        "",
        "relay.example",
        "ftp://relay.example",
        "http://relay.example",
        "http://192.168.50.2:9000",
        "https://",
        "https://relay.example/",
        "https://relay.example/v1",
        "https://user@relay.example",
        "https://relay.example?x",
        "https://relay.example#x",
        "https://relay.example:0",
        "https://relay.example:+1",
        "https://relay.example:99999",
        "https://[::1]443",
    ] {
        assert!(!valid_origin(bad), "{bad}");
    }
}

#[test]
fn a_grant_is_usable_until_it_expires() {
    assert!(usable(&grant("https://relay.example", 100), 99));
    assert!(!usable(&grant("https://relay.example", 100), 100));
    assert!(!usable(&grant("http://relay.example", 100), 0));
    let mut no_cid = grant("https://relay.example", 100);
    no_cid.cid.clear();
    assert!(!usable(&no_cid, 0));
}

#[test]
fn the_local_address_goes_first_unless_it_just_failed() {
    let lately = Some(LOCAL_AGAIN - Duration::from_secs(1));
    let long_ago = Some(LOCAL_AGAIN);
    assert_eq!(order(false, Route::Relay, lately), [Route::Local]);
    assert_eq!(
        order(true, Route::Local, None),
        [Route::Local, Route::Relay]
    );
    assert_eq!(
        order(true, Route::Local, lately),
        [Route::Local, Route::Relay]
    );
    assert_eq!(
        order(true, Route::Relay, lately),
        [Route::Relay, Route::Local]
    );
    assert_eq!(
        order(true, Route::Relay, long_ago),
        [Route::Local, Route::Relay]
    );
    assert_eq!(
        order(true, Route::Relay, None),
        [Route::Local, Route::Relay]
    );
}

#[test]
fn sync_caps_decide_about_the_grant() {
    let now = 1_000;
    let fresh = grant("https://relay.example", now + RENEW_BEFORE + 1);
    let due = grant("https://relay.example", now + RENEW_BEFORE);
    let with = json!(["push", "relay"]);
    let without = json!(["push"]);
    assert_eq!(after_sync(None, &with, now), GrantStep::Fetch);
    assert_eq!(after_sync(Some(&due), &with, now), GrantStep::Fetch);
    assert_eq!(after_sync(Some(&fresh), &with, now), GrantStep::Keep);
    assert_eq!(after_sync(Some(&fresh), &without, now), GrantStep::Drop);
    assert_eq!(after_sync(None, &without, now), GrantStep::Keep);
    assert_eq!(after_sync(None, &json!(null), now), GrantStep::Keep);
}

#[test]
fn the_relay_reply_must_be_a_usable_grant() {
    let reply =
        json!({"relay_origin": "https://relay.example", "cid": "c", "salt": "s", "expires": 50});
    assert_eq!(grant_of(&reply, 10).map(|g| g.expires), Some(50));
    assert_eq!(grant_of(&reply, 50), None);
    assert_eq!(
        grant_of(
            &json!({"relay_origin": "http://relay.example", "cid": "c", "salt": "s", "expires": 50}),
            10
        ),
        None
    );
    assert_eq!(grant_of(&json!({}), 10), None);
    assert_eq!(
        call_url(&grant("https://relay.example", 1)),
        "https://relay.example/v1/call/cid"
    );
}
