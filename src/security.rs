//! RESP credentials and TLS are initialized once, before either listener binds.
use beecache::resp2::Reply;
use bytes::Bytes;
use std::{env, ffi::OsString, fs::File, io::Read, sync::Arc};
use subtle::ConstantTimeEq;
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ServerConfig,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
};
use zeroize::Zeroizing;

const MAX_PASSWORD: usize = 1024;
type Secret = Zeroizing<[u8; MAX_PASSWORD + 2]>;

#[derive(Clone, Default)]
pub struct Security {
    pub tls: Option<TlsAcceptor>,
    pub password: Option<Arc<Secret>>,
}

fn read(path: OsString, max: usize) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(max + 1));
    File::open(path)
        .and_then(|file| file.take((max + 1) as u64).read_to_end(&mut bytes))
        .map_err(|_| "cannot read security file")?;
    if bytes.len() > max {
        return Err("security file too large");
    }
    Ok(bytes)
}

// Include length to distinguish a trailing zero byte from padding.
fn padded(input: &[u8]) -> Option<Secret> {
    if input.is_empty() || input.len() > MAX_PASSWORD {
        return None;
    }
    let mut data = Zeroizing::new([0; MAX_PASSWORD + 2]);
    data[..2].copy_from_slice(&(input.len() as u16).to_be_bytes());
    data[2..2 + input.len()].copy_from_slice(input);
    Some(data)
}

impl Security {
    pub fn load() -> Result<Self, &'static str> {
        let password = match (
            env::var_os("BEECACHE_PASSWORD"),
            env::var_os("BEECACHE_PASSWORD_FILE"),
        ) {
            (None, None) => None,
            (Some(_), Some(_)) => return Err("configure only one password source"),
            (Some(value), None) => Some(Zeroizing::new(
                value
                    .into_string()
                    .map_err(|_| "invalid password encoding")?
                    .into_bytes(),
            )),
            (None, Some(path)) => {
                let mut secret = read(path, MAX_PASSWORD + 2)?;
                if secret.ends_with(b"\n") {
                    secret.pop();
                    if secret.ends_with(b"\r") {
                        secret.pop();
                    }
                }
                Some(secret)
            }
        };
        let password = password
            .map(|raw| {
                padded(&raw)
                    .map(Arc::new)
                    .ok_or("password must be 1 to 1024 bytes")
            })
            .transpose()?;
        let tls = match (
            env::var_os("BEECACHE_TLS_CERT_FILE"),
            env::var_os("BEECACHE_TLS_KEY_FILE"),
        ) {
            (None, None) => None,
            (Some(cert), Some(key)) => {
                let pem = read(cert, 256 * 1024)?;
                let certs = CertificateDer::pem_slice_iter(&pem)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "invalid TLS certificate chain")?;
                if certs.is_empty() || certs.len() > 16 {
                    return Err("expected 1 to 16 TLS certificates");
                }
                let key = PrivateKeyDer::from_pem_slice(&read(key, 64 * 1024)?)
                    .map_err(|_| "invalid TLS private key")?;
                let config = ServerConfig::builder_with_provider(Arc::new(
                    tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
                ))
                .with_safe_default_protocol_versions()
                .map_err(|_| "invalid TLS protocol configuration")?
                .with_no_client_auth()
                .with_single_cert(certs, key)
                .map_err(|_| "invalid or mismatched TLS identity")?;
                Some(TlsAcceptor::from(Arc::new(config)))
            }
            _ => return Err("TLS requires both certificate and private key files"),
        };
        Ok(Self { password, tls })
    }
}

pub struct Access {
    password: Option<Arc<Secret>>,
    pub locked: bool,
}

impl Access {
    pub fn new(password: Option<Arc<Secret>>) -> Self {
        Self {
            locked: password.is_some(),
            password,
        }
    }
    pub fn check(&mut self, args: &[Bytes]) -> Option<Reply<'static>> {
        let (name, params) = args.split_first()?;
        if !name.eq_ignore_ascii_case(b"AUTH") {
            return self
                .locked
                .then_some(Reply::Error("NOAUTH Authentication required."));
        }
        self.locked = self.password.is_some();
        let (default, input) = match params {
            [p] => (true, p),
            [user, p] => (user.as_ref() == b"default", p),
            _ => return Some(Reply::Error("ERR wrong number of arguments")),
        };
        let Some(expected) = &self.password else {
            return Some(Reply::Error(
                "ERR AUTH called without a configured password",
            ));
        };
        let matches = padded(input).is_some_and(|v| bool::from(expected[..].ct_eq(&v[..])));
        if default && matches {
            self.locked = false;
            Some(Reply::Simple("OK"))
        } else {
            Some(Reply::Error(
                "WRONGPASS invalid username-password pair or user is disabled.",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_requires_explicit_configuration() {
        let mut access = Access::new(None);
        assert!(matches!(
            access.check(&[Bytes::from_static(b"AUTH"), Bytes::new()]),
            Some(Reply::Error(_))
        ));
        assert!(access.check(&[Bytes::from_static(b"PING")]).is_none());
        assert!(padded(&[]).is_none());
        assert!(padded(&[0; MAX_PASSWORD]).is_some());
        assert!(padded(&[0; MAX_PASSWORD + 1]).is_none());
    }

    #[test]
    fn auth_per_connection_and_failed_reauthentication() {
        let data = Bytes::copy_from_slice(&[0xff, 0, 1, 2]);
        let config = Some(Arc::new(padded(&data).unwrap()));
        let mut one = Access::new(config.clone());
        let mut two = Access::new(config);
        let auth = Bytes::from_static(b"aUtH");
        let get = Bytes::from_static(b"GET");
        let mut wrong = data.to_vec();
        wrong.push(0);
        for input in [
            vec![auth.clone()],
            vec![auth.clone(), wrong.into()],
            vec![auth.clone(), Bytes::from_static(b"unknown"), data.clone()],
        ] {
            assert!(matches!(one.check(&input), Some(Reply::Error(_))));
            assert!(one.locked);
        }
        assert!(matches!(
            one.check(&[auth.clone(), data.clone()]),
            Some(Reply::Simple("OK"))
        ));
        assert!(one.check(std::slice::from_ref(&get)).is_none());
        assert!(matches!(two.check(&[get]), Some(Reply::Error(_))));
        assert!(matches!(
            one.check(&[auth.clone(), Bytes::new()]),
            Some(Reply::Error(_))
        ));
        assert!(one.locked);
        assert!(matches!(
            two.check(&[auth, Bytes::from_static(b"default"), data]),
            Some(Reply::Simple("OK"))
        ));
    }
}
