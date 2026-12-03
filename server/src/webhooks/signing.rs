//! HTTP Message Signatures (RFC 9421) with ECDSA P-384, the Ed25519 key
//! transom publishes beside the P-384 one, and the content digest (RFC
//! 9530) a signature covers so it covers the body too.

use std::fmt::Write;

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair,
};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};

/// The value of a `Content-Digest` header for `body`.
pub(crate) fn content_digest(body: &[u8]) -> String {
    format!("sha-256=:{}:", STANDARD.encode(digest(&SHA256, body)))
}

/// The signature parameters: the covered components in order, then the
/// parameters, as RFC 9421 section 2.3 writes them.
pub(crate) fn parameters(components: &[&str], parameters: &[(&str, Parameter)]) -> String {
    let names: Vec<String> = components
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect();
    let mut value = format!("({})", names.join(" "));
    for (name, parameter) in parameters {
        match parameter {
            Parameter::Integer(number) => write!(value, ";{name}={number}"),
            Parameter::String(text) => write!(value, ";{name}=\"{text}\""),
        }
        .expect("writing to a String cannot fail");
    }
    value
}

pub(crate) enum Parameter {
    Integer(i64),
    String(String),
}

/// The signature base of RFC 9421 section 2.5: each covered component's
/// name and value on a line, then the signature parameters.
pub(crate) fn base(components: &[(&str, &str)], parameters: &str) -> String {
    let mut base = String::new();
    for (name, value) in components {
        writeln!(base, "\"{name}\": {value}").expect("writing to a String cannot fail");
    }
    write!(base, "\"@signature-params\": {parameters}").expect("writing to a String cannot fail");
    base
}

/// The length of each of a P-384 public key's two coordinates.
const P384_SIZE: usize = 48;

/// An Ed25519 key that transom publishes but does not sign with, and the
/// JWK of its public half.
pub(crate) struct Ed25519Key {
    pair: Ed25519KeyPair,
}

impl Ed25519Key {
    pub(crate) fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, String> {
        let pair = Ed25519KeyPair::from_pkcs8_maybe_unchecked(pkcs8)
            .map_err(|error| format!("the Ed25519 key is not an Ed25519 key: {error}"))?;
        Ok(Self { pair })
    }

    /// The public key as a JWK, named by its thumbprint.
    pub(crate) fn jwk(&self) -> Value {
        let x = URL_SAFE_NO_PAD.encode(self.pair.public_key().as_ref());
        let kid = thumbprint(&format!(
            "{{\"crv\":\"Ed25519\",\"kty\":\"OKP\",\"x\":\"{x}\"}}"
        ));
        json!({
            "kty": "OKP",
            "crv": "Ed25519",
            "x": x,
            "kid": kid,
            "alg": "EdDSA",
            "use": "sig",
        })
    }
}

/// A P-384 key that signs webhooks, and the JWK of its public half.
pub(crate) struct P384Key {
    pair: EcdsaKeyPair,
    pub(crate) kid: String,
}

impl P384Key {
    /// The algorithm this key signs with, as RFC 9421 names it.
    pub(crate) const ALGORITHM: &str = "ecdsa-p384-sha384";

    pub(crate) fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, String> {
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, pkcs8)
            .map_err(|error| format!("the P-384 key is not a P-384 key: {error}"))?;
        let (x, y) = coordinates(pair.public_key().as_ref());
        let kid = thumbprint(&format!(
            "{{\"crv\":\"P-384\",\"kty\":\"EC\",\"x\":\"{x}\",\"y\":\"{y}\"}}"
        ));
        Ok(Self { pair, kid })
    }

    /// A new key, as PKCS #8.
    pub(crate) fn generate() -> Vec<u8> {
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, &SystemRandom::new())
            .expect("the system can generate a key")
            .as_ref()
            .to_vec()
    }

    /// Signs `base` as RFC 9421 section 3.3.5 writes an ecdsa-p384-sha384
    /// signature: r and s, each 48 bytes, one after the other. The FIXED
    /// algorithm makes that form; the ASN1 one would make DER, which
    /// receivers refuse.
    pub(crate) fn sign(&self, base: &str) -> String {
        let signature = self
            .pair
            .sign(&SystemRandom::new(), base.as_bytes())
            .expect("a P-384 key can sign");
        STANDARD.encode(signature.as_ref())
    }

    /// The public key as a JWK, named by its thumbprint.
    pub(crate) fn jwk(&self) -> Value {
        let (x, y) = coordinates(self.pair.public_key().as_ref());
        json!({
            "kty": "EC",
            "crv": "P-384",
            "x": x,
            "y": y,
            "kid": self.kid,
            "alg": "ES384",
            "use": "sig",
        })
    }
}

/// The x and y of an uncompressed P-384 point (0x04, then x, then y),
/// each base64url-encoded.
fn coordinates(point: &[u8]) -> (String, String) {
    let (x, y) = point[1..].split_at(P384_SIZE);
    (URL_SAFE_NO_PAD.encode(x), URL_SAFE_NO_PAD.encode(y))
}

/// The JWK thumbprint of a public key (RFC 7638): the SHA-256 of its
/// required members, in order, with no spaces.
fn thumbprint(members: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, members.as_bytes()))
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ECDSA_P384_SHA384_FIXED, ED25519, UnparsedPublicKey};
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

    use super::{Ed25519Key, P384Key, Parameter, base, content_digest, parameters};

    /// RFC 9421's test-key-ed25519, from its appendix B.1.4.
    const ED25519_KEY: &str = "MC4CAQAwBQYDK2VwBCIEIJ+DYvh6SEqVTm50DFtMDoQikTmiCqirVv9mWG9qfSnF";

    /// A P-384 key made for these tests. RFC 9421 has no P-384 test key,
    /// and wicket's tests verify with this same key, so a signature made
    /// here can be checked there.
    const P384_KEY: &str = "MIG2AgEAMBAGByqGSM49AgEGBSuBBAAiBIGeMIGbAgEBBDCLu2fapUSddkg178jFWdmu94WhIqw/wwZr/H06x97FU5smqAXTWebQB+/GFzXvbDGhZANiAAQ4mFi8FYxYJhD1OSy9zwxgccGfL8gqi4Y5PNYfeeN5Drwe3WGcsFMMyZfh6RWhjsL+Vhy1fRlCFH58Pe5Is7H6NuK46Wr4C2BP8+T7LqV4/YAqAYTqcRcDy8LSCPgxQEA=";

    fn ed25519_key() -> Ed25519Key {
        Ed25519Key::from_pkcs8(&STANDARD.decode(ED25519_KEY).unwrap()).unwrap()
    }

    fn p384_key() -> P384Key {
        P384Key::from_pkcs8(&STANDARD.decode(P384_KEY).unwrap()).unwrap()
    }

    /// The public half of [`P384_KEY`], as an uncompressed point.
    fn p384_public(key: &P384Key) -> UnparsedPublicKey<Vec<u8>> {
        let jwk = key.jwk();
        let mut point = vec![4];
        for coordinate in ["x", "y"] {
            point.extend(
                URL_SAFE_NO_PAD
                    .decode(jwk[coordinate].as_str().unwrap())
                    .unwrap(),
            );
        }
        UnparsedPublicKey::new(&ECDSA_P384_SHA384_FIXED, point)
    }

    #[test]
    fn builds_rfc_9421s_ed25519_example_base_exactly() {
        let names = [
            "date",
            "@method",
            "@path",
            "@authority",
            "content-type",
            "content-length",
        ];
        let values = [
            "Tue, 20 Apr 2021 02:07:55 GMT",
            "POST",
            "/foo",
            "example.com",
            "application/json",
            "18",
        ];
        let parameters = parameters(
            &names,
            &[
                ("created", Parameter::Integer(1_618_884_473)),
                ("keyid", Parameter::String("test-key-ed25519".to_owned())),
            ],
        );
        let components: Vec<(&str, &str)> = names.into_iter().zip(values).collect();
        let base = base(&components, &parameters);
        let public = URL_SAFE_NO_PAD
            .decode(ed25519_key().jwk()["x"].as_str().unwrap())
            .unwrap();
        let signature = STANDARD.decode("wqcAqbmYJ2ji2glfAMaRy4gruYYnx2nEFN2HN6jrnDnQCK1u02Gb04v9EDgwUPiu4A0w6vuQv5lIp5WPpBKRCw==").unwrap();
        UnparsedPublicKey::new(&ED25519, public)
            .verify(base.as_bytes(), &signature)
            .unwrap();
    }

    /// The signature base that these tests and wicket's
    /// `TestP384Key_verifiesASignatureTransomMade` share. That test checks
    /// a signature [`signs_ecdsa_p384_sha384_as_r_and_s`] made.
    const P384_BASE: &str = "\"@method\": POST\n\"@signature-params\": (\"@method\");created=1618884473;keyid=\"test-key-p384\";alg=\"ecdsa-p384-sha384\"";

    #[test]
    fn signs_ecdsa_p384_sha384_as_r_and_s() {
        let key = p384_key();
        let signature = STANDARD.decode(key.sign(P384_BASE)).unwrap();
        assert_eq!(signature.len(), 96, "r and s, 48 bytes each, not DER");
        p384_public(&key)
            .verify(P384_BASE.as_bytes(), &signature)
            .unwrap();
    }

    /// A signature that Go's `crypto/ecdsa` made over [`P384_BASE`] with
    /// [`P384_KEY`], written as r and s the way wicket's tests sign, so
    /// transom and wicket agree on the form in both directions.
    #[test]
    fn verifies_a_signature_wicket_would_accept() {
        let signature = STANDARD.decode("4+7myqjw3Wvh3yMPwecCbe0K44pUcsw1IfGX+HNqc79CEsFYBF6xgUk/6aM3teS7I6lNq49md7PJfNH0pgWafdRfjm8jHfSNzFbXaL+IiEZNoS6nAgY89Xcufc9DyxAE").unwrap();
        p384_public(&p384_key())
            .verify(P384_BASE.as_bytes(), &signature)
            .unwrap();
    }

    #[test]
    fn names_each_key_by_its_thumbprint() {
        let cases = [
            (
                p384_key().jwk(),
                "iGh-NwHXxiQlDIOhDOEmVvCmdjn7Ydg1neCWZ8U5684",
            ),
            (
                ed25519_key().jwk(),
                "poqkLGiymh_W0uP6PZFw-dvez3QJT5SolqXBCW38r0U",
            ),
        ];
        for (jwk, kid) in cases {
            assert_eq!(jwk["kid"], kid, "{jwk}");
        }
        assert_eq!(
            ed25519_key().jwk()["x"],
            "JrQLj5P_89iXES9-vFgrIy29clF9CC_oPPsw3c5D0bs"
        );
    }

    #[test]
    fn generates_keys_it_can_use() {
        assert!(P384Key::from_pkcs8(&P384Key::generate()).is_ok());
        assert!(P384Key::from_pkcs8(b"not a key").is_err());
        assert!(P384Key::from_pkcs8(&STANDARD.decode(ED25519_KEY).unwrap()).is_err());
        assert!(Ed25519Key::from_pkcs8(b"not a key").is_err());
    }

    #[test]
    fn digests_the_body() {
        assert_eq!(
            content_digest(b"{\"hello\": \"world\"}\n"),
            "sha-256=:RK/0qy18MlBSVnWgjwz6lZEWjP/lF5HF9bvEF8FabDg=:"
        );
    }
}
