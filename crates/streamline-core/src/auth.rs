//! RFC 7616 digest authentication of HTTP requests.
//!
//! The admin key never crosses the wire: a client proves possession by
//! hashing it with a challenge nonce (SHA-256, `qop=auth`), and the device
//! tracks each nonce's count so a captured exchange authorizes nothing.

use http_auth::ChallengeParser;
use rand::{RngExt, rand_core::UnwrapErr, rngs::SysRng};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// The one account this single-owner device has.
pub const USERNAME: &str = "admin";
/// The protection space named in every challenge. Fixed: the admin key is
/// already unique per device, so the realm only labels the prompt.
pub const REALM: &str = "streamline";

/// How long a minted nonce authorizes requests. Long enough that an unlock
/// window's writes reuse one challenge; short enough that a captured nonce
/// is not a durable artifact.
const NONCE_TTL_MS: u64 = 60 * 60 * 1_000;
const NONCE_BYTES: usize = 16;
/// Live nonces kept, one per concurrent client. A fifth client evicts the
/// oldest and that client re-challenges through `stale`, so the table stays
/// bounded without locking anyone out.
const MAX_NONCES: usize = 4;

/// Outcome of checking one request's `Authorization` header.
#[derive(Debug, Eq, PartialEq)]
pub enum Verdict {
    Authorized,
    /// `stale` means the credentials were not disproven — the nonce was
    /// unknown, expired, or its count was reused — so the client should
    /// retry against a fresh challenge without re-asking for the key.
    Denied {
        stale: bool,
    },
}

struct Nonce {
    value: String,
    issued_at_ms: u64,
    /// Highest accepted nonce count; a request must exceed it, so replaying
    /// a captured exchange fails even byte-identical.
    last_count: u32,
}

/// Server-side digest state: the live nonce table.
#[derive(Default)]
pub struct DigestAuthenticator {
    nonces: Vec<Nonce>,
}

impl DigestAuthenticator {
    /// Mint a fresh nonce and return the `WWW-Authenticate` header value for
    /// a 401 response. `stale` tells a client its key is still right and
    /// only the nonce needs renewing.
    pub fn challenge(&mut self, now_ms: u64, stale: bool) -> String {
        self.nonces
            .retain(|nonce| now_ms.saturating_sub(nonce.issued_at_ms) < NONCE_TTL_MS);
        if self.nonces.len() >= MAX_NONCES {
            self.nonces.remove(0);
        }
        let nonce = hex::encode(UnwrapErr(SysRng).random::<[u8; NONCE_BYTES]>());
        self.nonces.push(Nonce {
            value: nonce.clone(),
            issued_at_ms: now_ms,
            last_count: 0,
        });
        let stale = if stale { ", stale=true" } else { "" };
        format!(
            "Digest realm=\"{REALM}\", qop=\"auth\", algorithm=SHA-256, nonce=\"{nonce}\"{stale}"
        )
    }

    /// Check a request against the admin key. An empty key authorizes
    /// everything so an unprovisioned device can be commissioned over its
    /// own setup AP; `method` and `uri` must be the ones the request
    /// actually used, because the response hash binds them.
    pub fn authorize(
        &mut self,
        secret: &str,
        method: &str,
        uri: &str,
        authorization: Option<&str>,
        now_ms: u64,
    ) -> Verdict {
        if secret.is_empty() {
            return Verdict::Authorized;
        }
        let denied = Verdict::Denied { stale: false };
        // Credentials share the grammar of a challenge (RFC 9110, section 11.4).
        let Some(Ok(credentials)) =
            authorization.and_then(|header| ChallengeParser::new(header).next())
        else {
            return denied;
        };
        let given = |name: &str| {
            let mut parameters = credentials.params.iter();
            parameters
                .find(|(parameter, _)| parameter.eq_ignore_ascii_case(name))
                .map_or_else(String::new, |(_, value)| value.to_unescaped())
        };
        if !credentials.scheme.eq_ignore_ascii_case("Digest")
            || given("username") != USERNAME
            || given("realm") != REALM
            || given("uri") != uri
            || given("qop") != "auth"
            || given("algorithm") != "SHA-256"
        {
            return denied;
        }
        let Ok(count) = u32::from_str_radix(&given("nc"), 16) else {
            return denied;
        };

        let Some(nonce) = self.nonces.iter_mut().find(|nonce| {
            nonce.value == given("nonce")
                && now_ms.saturating_sub(nonce.issued_at_ms) < NONCE_TTL_MS
                && nonce.last_count < count
        }) else {
            return Verdict::Denied { stale: true };
        };
        let ha1 = sha256_hex(&format!("{USERNAME}:{REALM}:{secret}"));
        let ha2 = sha256_hex(&format!("{method}:{uri}"));
        let expected = sha256_hex(&format!(
            "{ha1}:{}:{}:{}:auth:{ha2}",
            nonce.value,
            given("nc"),
            given("cnonce")
        ));
        if !bool::from(expected.as_bytes().ct_eq(given("response").as_bytes())) {
            return denied;
        }
        nonce.last_count = count;
        Verdict::Authorized
    }
}

fn sha256_hex(text: &str) -> String {
    hex::encode(Sha256::digest(text))
}

#[cfg(test)]
mod tests {
    use digest_auth::{Algorithm, AlgorithmType, AuthContext, HttpMethod, WwwAuthenticateHeader};

    use super::*;

    const SECRET: &str = "console-secret";
    const MD5: Algorithm = Algorithm {
        algo: AlgorithmType::MD5,
        sess: false,
    };
    const DENIED: Verdict = Verdict::Denied { stale: false };
    const STALE: Verdict = Verdict::Denied { stale: true };

    /// A client that took one challenge.
    struct Client(WwwAuthenticateHeader);

    impl Client {
        fn challenged_by(auth: &mut DigestAuthenticator, now_ms: u64) -> Self {
            Self(digest_auth::parse(&auth.challenge(now_ms, false)).expect("a valid challenge"))
        }

        /// The header of the next request, which counts one higher.
        fn sign(&mut self, secret: &str, method: &str, uri: &str) -> String {
            let method = HttpMethod(method.into());
            let context =
                AuthContext::new_with_method(USERNAME, secret, uri, None::<&[u8]>, method);
            self.0
                .respond(&context)
                .expect("a valid answer")
                .to_string()
        }
    }

    fn restart(auth: &mut DigestAuthenticator, header: &str, now_ms: u64) -> Verdict {
        auth.authorize(SECRET, "POST", "/api/restart", Some(header), now_ms)
    }

    #[test]
    fn an_empty_secret_authorizes_commissioning_writes() {
        let mut auth = DigestAuthenticator::default();
        assert_eq!(
            auth.authorize("", "POST", "/api/settings/wifi", None, 0),
            Verdict::Authorized
        );
    }

    #[test]
    fn a_missing_or_malformed_header_is_denied_without_stale() {
        let mut auth = DigestAuthenticator::default();
        for header in [None, Some("Bearer console-secret"), Some("Digest")] {
            assert_eq!(
                auth.authorize(SECRET, "POST", "/api/restart", header, 0),
                DENIED
            );
        }
    }

    #[test]
    fn a_correct_response_authorizes_and_a_wrong_key_does_not() {
        let mut auth = DigestAuthenticator::default();
        let mut client = Client::challenged_by(&mut auth, 0);

        let wrong = client.sign("wrong-key", "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &wrong, 10), DENIED);

        let right = client.sign(SECRET, "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &right, 10), Verdict::Authorized);
    }

    /// The replay defense: a captured exchange reuses a nonce count, and the
    /// device refuses it even though every byte is authentic.
    #[test]
    fn a_replayed_nonce_count_is_stale() {
        let mut auth = DigestAuthenticator::default();
        let mut client = Client::challenged_by(&mut auth, 0);
        let header = client.sign(SECRET, "POST", "/api/restart");

        assert_eq!(restart(&mut auth, &header, 10), Verdict::Authorized);
        assert_eq!(restart(&mut auth, &header, 20), STALE);

        let next = client.sign(SECRET, "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &next, 30), Verdict::Authorized);
    }

    /// The response hash binds method and URI, so a captured credential
    /// cannot be redirected at a different endpoint.
    #[test]
    fn a_response_authorizes_only_its_own_method_and_uri() {
        let mut auth = DigestAuthenticator::default();
        let mut client = Client::challenged_by(&mut auth, 0);

        for (method, uri) in [("GET", "/api/restart"), ("POST", "/api/factory-reset")] {
            let header = client.sign(SECRET, method, uri);
            assert_eq!(restart(&mut auth, &header, 10), DENIED, "{method} {uri}");
            let redirected = header.replace(uri, "/api/restart");
            assert_eq!(restart(&mut auth, &redirected, 10), DENIED);
        }
    }

    /// RFC 7616 lets a client that names no algorithm use MD5.
    #[test]
    fn a_weaker_algorithm_or_protection_is_denied() {
        let mut auth = DigestAuthenticator::default();
        let mut client = Client::challenged_by(&mut auth, 0);

        let sha256 = std::mem::replace(&mut client.0.algorithm, MD5);
        let md5 = client.sign(SECRET, "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &md5, 10), DENIED);
        let unnamed = md5.replace(", algorithm=MD5", "");
        assert_ne!(unnamed, md5);
        assert_eq!(restart(&mut auth, &unnamed, 10), DENIED);

        client.0.algorithm = sha256;
        client.0.qop = None;
        let without_count = client.sign(SECRET, "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &without_count, 10), DENIED);
    }

    #[test]
    fn an_unknown_or_expired_nonce_is_stale() {
        let mut auth = DigestAuthenticator::default();
        let mut stranger = Client::challenged_by(&mut DigestAuthenticator::default(), 0);
        let unknown = stranger.sign(SECRET, "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &unknown, 0), STALE);

        let mut client = Client::challenged_by(&mut auth, 0);
        let header = client.sign(SECRET, "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &header, NONCE_TTL_MS), STALE);
    }

    #[test]
    fn the_nonce_table_stays_bounded_and_evicts_the_oldest() {
        let mut auth = DigestAuthenticator::default();
        let mut first = Client::challenged_by(&mut auth, 0);
        for _ in 0..MAX_NONCES {
            auth.challenge(1, false);
        }
        assert_eq!(auth.nonces.len(), MAX_NONCES);
        let header = first.sign(SECRET, "POST", "/api/restart");
        assert_eq!(restart(&mut auth, &header, 2), STALE);
    }

    #[test]
    fn a_stale_challenge_says_so_and_a_fresh_one_does_not() {
        let mut auth = DigestAuthenticator::default();
        assert!(auth.challenge(0, true).contains("stale=true"));
        assert!(!auth.challenge(0, false).contains("stale"));
    }
}
