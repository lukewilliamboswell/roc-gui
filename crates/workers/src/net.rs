//! Finding a server by its name, and deciding whom to trust about it.

use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};
use std::sync::{Arc, LazyLock};
#[cfg(unix)]
use std::{
    ffi::CString,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

/// Every address of a host, or the resolver's number for why it has none. This
/// blocks.
#[cfg(unix)]
pub fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, i32> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(address, port)]);
    }
    let name = CString::new(host).map_err(|_| libc::EAI_NONAME)?;
    let mut found = std::ptr::null_mut();
    // SAFETY: the hints are whole, and the list is freed below, once.
    unsafe {
        let mut hints: libc::addrinfo = std::mem::zeroed();
        hints.ai_socktype = libc::SOCK_STREAM;
        let status = libc::getaddrinfo(name.as_ptr(), std::ptr::null(), &hints, &mut found);
        if status != 0 {
            return Err(status);
        }
        let mut addresses = Vec::new();
        let mut next = found;
        while let Some(entry) = next.as_ref() {
            match entry.ai_family {
                libc::AF_INET => {
                    let address = &*entry.ai_addr.cast::<libc::sockaddr_in>();
                    let ip = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
                    addresses.push(SocketAddr::new(ip.into(), port));
                }
                libc::AF_INET6 => {
                    let address = &*entry.ai_addr.cast::<libc::sockaddr_in6>();
                    let ip = Ipv6Addr::from(address.sin6_addr.s6_addr);
                    let scope = address.sin6_scope_id;
                    addresses.push(std::net::SocketAddrV6::new(ip, port, 0, scope).into());
                }
                _ => {}
            }
            next = entry.ai_next;
        }
        libc::freeaddrinfo(found);
        Ok(addresses)
    }
}

/// Who may vouch for a server. `None` when `more` can't be used. This reads
/// files the first time.
pub fn trust(more: Option<Vec<CertificateDer<'static>>>) -> Option<Arc<ClientConfig>> {
    static SYSTEM: LazyLock<RootCertStore> = LazyLock::new(|| {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        roots
    });
    static ALONE: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| configured(SYSTEM.clone()));
    let Some(more) = more else {
        return Some(ALONE.clone());
    };
    let mut roots = SYSTEM.clone();
    for root in more {
        roots.add(root).ok()?;
    }
    Some(configured(roots))
}

#[expect(
    deprecated,
    reason = "the provider that is not needs a C library of its own to link"
)]
fn configured(roots: RootCertStore) -> Arc<ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the provider has every default version")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

/// Let a write that nobody reads any more fail, instead of ending the
/// application. Call it before anything else. Programs that a job starts have
/// the signal again.
pub fn survive_broken_pipes() {
    #[cfg(unix)]
    // SAFETY: ignoring a signal runs nothing.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN)
    };
}
