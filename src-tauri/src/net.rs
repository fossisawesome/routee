//! Outbound HTTPS for routee's own requests (model APIs, opencode Zen, remote MCP servers).
//!
//! Every client is built from one TLS config that uses the aws-lc-rs provider and offers the
//! hybrid post-quantum key exchange X25519MLKEM768 first. A server that supports it gets a
//! session key that stays secret even against a future quantum computer ("harvest now, decrypt
//! later"). A server that doesn't falls back to classical X25519 over the same handshake.
//!
//! Server certificates are still checked with classical signatures (the web PKI has no
//! post-quantum certificates yet). That only has to hold at handshake time, so it is not
//! exposed to recorded traffic being decrypted later.

use rustls::crypto::aws_lc_rs;
use rustls::ClientConfig;
use std::sync::{Arc, OnceLock};

/// The shared TLS config: aws-lc-rs, hybrid ML-KEM first, Mozilla's root store.
pub fn tls_config() -> Arc<ClientConfig> {
    static CFG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let mut cfg = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("aws-lc-rs supports the default TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        // reqwest is built without HTTP/2, and a preconfigured config must set ALPN itself.
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        Arc::new(cfg)
    })
    .clone()
}

/// A reqwest builder that uses [`tls_config`]. Add timeouts etc. and call `build()`.
pub fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder().use_preconfigured_tls((*tls_config()).clone())
}

/// A plain client with the post-quantum TLS config.
pub fn client() -> reqwest::Result<reqwest::Client> {
    client_builder().build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::NamedGroup;

    #[test]
    fn hybrid_pq_group_is_offered_first() {
        let groups: Vec<NamedGroup> = tls_config().crypto_provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups.first(), Some(&NamedGroup::X25519MLKEM768), "offered groups: {groups:?}");
        // A classical group must stay available so servers without ML-KEM still connect.
        assert!(groups.contains(&NamedGroup::X25519));
    }

    #[test]
    fn clients_build() {
        assert!(client().is_ok());
    }

    /// Connects to each host routee talks to and prints the negotiated key exchange group.
    /// Needs the network: `cargo test probe_provider_hosts -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn probe_provider_hosts() {
        use std::io::Write;
        use std::net::TcpStream;
        let hosts = [
            "api.anthropic.com",
            "api.openai.com",
            "openrouter.ai",
            "opencode.ai",
        ];
        for host in hosts {
            let name = host.to_string().try_into().unwrap();
            let mut conn = rustls::ClientConnection::new(tls_config(), name).unwrap();
            let result = TcpStream::connect((host, 443)).map_err(|e| e.to_string()).and_then(|mut sock| {
                let mut tls = rustls::Stream::new(&mut conn, &mut sock);
                tls.write_all(format!("HEAD / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes())
                    .map_err(|e| e.to_string())
            });
            match result {
                Ok(()) => println!(
                    "{host}: {:?} over {:?}",
                    conn.negotiated_key_exchange_group().map(|g| g.name()),
                    conn.protocol_version()
                ),
                Err(e) => println!("{host}: failed: {e}"),
            }
        }
    }
}
