use leafmcp_types::{Error, Result};
use url::{Host, Url};

/// A device's address, reduced to its origin: everything leafmcp talks to
/// lives under `/api` on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceAddress {
    /// `https://host[:port]`, the credential cache key.
    pub origin: String,
    /// Host name or IP address, without IPv6 brackets.
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

impl DeviceAddress {
    /// Accepts `host`, `host:port` or a full http(s) URL; https is assumed
    /// without a scheme. Paths and queries are ignored.
    pub fn parse(input: &str) -> Result<Self> {
        let input = input.trim();
        let with_scheme = if input.contains("://") {
            input.to_owned()
        } else {
            format!("https://{input}")
        };
        let url = Url::parse(&with_scheme)
            .map_err(|e| Error::InvalidArgument(format!("device URL {input:?}: {e}")))?;
        let tls = match url.scheme() {
            "https" => true,
            "http" => false,
            other => {
                return Err(Error::InvalidArgument(format!(
                    "device URL {input:?}: unsupported scheme {other:?} (use http or https)"
                )));
            }
        };
        let host = match url.host() {
            Some(Host::Domain(domain)) => domain.to_owned(),
            Some(Host::Ipv4(ip)) => ip.to_string(),
            Some(Host::Ipv6(ip)) => ip.to_string(),
            None => {
                return Err(Error::InvalidArgument(format!(
                    "device URL {input:?} has no host"
                )));
            }
        };
        let port = url
            .port_or_known_default()
            .ok_or_else(|| Error::InvalidArgument(format!("device URL {input:?} has no port")))?;
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            host,
            port,
            tls,
        })
    }

    /// The same device over the other scheme on its default port, for a
    /// login that finds HTTPS disabled.
    pub fn with_scheme(&self, tls: bool) -> Result<Self> {
        let scheme = if tls { "https" } else { "http" };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        Self::parse(&format!("{scheme}://{host}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bare_hosts_and_urls() -> Result<()> {
        let bare = DeviceAddress::parse("192.168.5.165")?;
        assert_eq!(bare.origin, "https://192.168.5.165");
        assert_eq!(
            (bare.host.as_str(), bare.port, bare.tls),
            ("192.168.5.165", 443, true)
        );

        let http = DeviceAddress::parse("http://kvm.local:8080/some/path?x=1")?;
        assert_eq!(http.origin, "http://kvm.local:8080");
        assert_eq!((http.port, http.tls), (8080, false));

        let v6 = DeviceAddress::parse("https://[fe80::1]:8443")?;
        assert_eq!((v6.host.as_str(), v6.port), ("fe80::1", 8443));
        assert_eq!(v6.with_scheme(false)?.origin, "http://[fe80::1]");

        assert!(DeviceAddress::parse("ftp://x").is_err());
        Ok(())
    }
}
