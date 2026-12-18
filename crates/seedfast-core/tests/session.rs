#![allow(clippy::unwrap_used, clippy::expect_used)]

use seedfast_core::api::{ApiError, Session};
use seedfast_core::endpoint::Endpoint;
use seedfast_testkit::{Answer, FakeQbt, PASSWORD, USERNAME};

fn endpoint(fake: &FakeQbt) -> Endpoint {
    Endpoint {
        url: fake.url(),
        username: USERNAME.into(),
    }
}

#[test]
fn connect_with_good_password_keeps_the_cookie() {
    let fake = FakeQbt::start();

    let session = Session::connect(&endpoint(&fake), Some(PASSWORD)).unwrap();
    let body = session.get("/api/v2/app/version", &[]).unwrap();

    assert_eq!(body, "v5.2.4");
    assert_eq!(session.version(), "v5.2.4");
    let last = fake.requests().pop().unwrap();
    assert!(last.authorized, "the call carried the login cookie");
    assert_eq!(last.header("Referer"), Some(fake.url().as_str()));
}

#[test]
fn wrong_password_is_auth() {
    let fake = FakeQbt::start();

    let err = Session::connect(&endpoint(&fake), Some("wrong")).unwrap_err();

    assert_eq!(err, ApiError::Auth);
}

#[test]
fn missing_password_when_the_engine_wants_one_is_auth() {
    let fake = FakeQbt::start();

    let err = Session::connect(&endpoint(&fake), None).unwrap_err();

    assert_eq!(err, ApiError::Auth);
}

#[test]
fn forbidden_login_is_banned() {
    let fake = FakeQbt::start();
    fake.ban();

    let err = Session::connect(&endpoint(&fake), Some(PASSWORD)).unwrap_err();

    assert_eq!(err, ApiError::Banned);
}

#[test]
fn version_4_is_too_old() {
    let fake = FakeQbt::start();
    fake.route("app/version", Answer::ok("v4.6.7"));

    let err = Session::connect(&endpoint(&fake), Some(PASSWORD)).unwrap_err();

    assert_eq!(
        err,
        ApiError::TooOld {
            version: "v4.6.7".into()
        }
    );
}

#[test]
fn no_listener_is_unreachable() {
    let url = {
        let fake = FakeQbt::start();
        fake.url()
    };
    let closed = Endpoint {
        url,
        username: USERNAME.into(),
    };

    let err = Session::connect(&closed, Some(PASSWORD)).unwrap_err();

    assert!(matches!(err, ApiError::Unreachable(_)), "{err:?}");
}

#[test]
fn empty_password_skips_login_on_bypass() {
    let fake = FakeQbt::start();
    fake.set_password(None);

    let session = Session::connect(&endpoint(&fake), None).unwrap();

    assert_eq!(session.version(), "v5.2.4");
    assert!(fake.requests_to("auth/login").is_empty());
}

#[test]
fn expired_cookie_logs_in_again_once() {
    let fake = FakeQbt::start();
    let session = Session::connect(&endpoint(&fake), Some(PASSWORD)).unwrap();
    fake.expire_sessions();

    let body = session
        .get("/api/v2/sync/maindata", &[("rid", "0")])
        .unwrap();

    assert!(body.contains("\"full_update\""));
    assert_eq!(fake.requests_to("auth/login").len(), 2);
}

#[test]
fn a_second_forbidden_answer_is_auth() {
    let fake = FakeQbt::start();
    let session = Session::connect(&endpoint(&fake), Some(PASSWORD)).unwrap();
    fake.queue("sync/maindata", Answer::new(403, "Forbidden"));
    fake.queue("sync/maindata", Answer::new(403, "Forbidden"));

    let err = session
        .get("/api/v2/sync/maindata", &[("rid", "0")])
        .unwrap_err();

    assert_eq!(err, ApiError::Auth);
    assert_eq!(fake.requests_to("auth/login").len(), 2);
    assert_eq!(fake.requests_to("sync/maindata").len(), 2);
}

#[test]
fn other_failures_carry_status_and_body() {
    let fake = FakeQbt::start();
    let session = Session::connect(&endpoint(&fake), Some(PASSWORD)).unwrap();
    fake.route("torrents/add", Answer::new(409, "Conflict"));

    let err = session
        .post_form(
            "/api/v2/torrents/add",
            &[("urls", "magnet:?xt=urn:btih:nothex")],
        )
        .unwrap_err();

    assert_eq!(
        err,
        ApiError::Http {
            status: 409,
            body: "Conflict".into()
        }
    );
}
