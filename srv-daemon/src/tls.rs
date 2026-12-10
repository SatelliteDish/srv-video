//! Serving over HTTPS, with a certificate from files, or from Let's Encrypt without any other setup.
use axum::Router;
use axum_server::{Handle, tls_rustls::RustlsConfig};
use futures::StreamExt as _;
use rustls_acme::{AcmeConfig, caches::DirCache};
use srv_core::host::config::TlsConfig;
use std::{
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};
use tracing::{error, info};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

/// Serves `router` at `address` until `handle` says to stop.
pub async fn serve(router: Router, address: SocketAddr, tls: &TlsConfig, data_dir: &Path, handle: Handle<SocketAddr>) -> io::Result<()> {
    let service = router.into_make_service();
    match (&tls.cert_file, &tls.key_file, tls.acme_domains.is_empty()) {
        (Some(cert), Some(key), true) => {
            let config = RustlsConfig::from_pem_file(cert, key)
                .await
                .map_err(|e| invalid(format!("couldn't read the certificate at {} and key at {}: {e}", cert.display(), key.display())))?;
            axum_server::bind_rustls(address, config).handle(handle).serve(service).await
        }
        (None, None, false) => {
            let acceptor = acme(tls, data_dir)?;
            axum_server::bind(address).acceptor(acceptor).handle(handle).serve(service).await
        }
        _ => Err(invalid("server.tls needs either cert_file and key_file, or acme_domains")),
    }
}

fn acme(tls: &TlsConfig, data_dir: &Path) -> io::Result<rustls_acme::axum::AxumAcceptor> {
    let contacts = tls.acme_email.iter().map(|email| format!("mailto:{email}"));
    // Kept with the host's data, so a restart doesn't use up Let's Encrypt's limits on new ones.
    let cache: PathBuf = data_dir.join("acme");
    // The certificate's private key goes in here, and this library writes files anyone can read.
    srv_core::dirs::create_private_dir(&cache).map_err(io::Error::other)?;
    let mut config = AcmeConfig::new(tls.acme_domains.clone()).contact(contacts).cache(DirCache::new(cache));
    if let Some(directory) = &tls.acme_directory {
        config = config.directory(directory);
    } else {
        config = config.directory_lets_encrypt(true);
    }
    if let Some(ca_file) = &tls.acme_directory_ca_file {
        config = config.client_tls_config(client_config(ca_file)?);
    }

    let mut state = config.state();
    let server_config = rustls::ServerConfig::builder().with_no_client_auth().with_cert_resolver(state.resolver());
    let acceptor = state.axum_acceptor(Arc::new(server_config));
    tokio::spawn(async move {
        while let Some(event) = state.next().await {
            match event {
                Ok(event) => info!("Certificates: {event:?}"),
                Err(e) => error!("Could not get a certificate: {e:?}"),
            }
        }
    });
    Ok(acceptor)
}

/// How to reach a certificate authority that's only trusted because you say so.
fn client_config(ca_file: &Path) -> io::Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    let pem = std::fs::read(ca_file).map_err(|e| invalid(format!("couldn't read {}: {e}", ca_file.display())))?;
    for certificate in rustls_pemfile::certs(&mut pem.as_slice()) {
        roots.add(certificate?).map_err(|e| invalid(format!("{} isn't usable: {e}", ca_file.display())))?;
    }
    Ok(Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth()))
}
