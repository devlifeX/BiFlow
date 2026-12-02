//! Asks a running Mihomo to drop its TUN before the process is ended.
//!
//! Windows has no signal a windowless process can receive: `taskkill` without
//! `/F` always fails for Mihomo. Disabling the TUN through the controller lets
//! it remove its own routes and firewall filters first (ADR 0141).

use std::{path::Path, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
struct Controller {
    address: String,
    secret: String,
}

/// Top-level controller address and secret of a generated config.
fn controller(yaml: &str) -> Option<Controller> {
    let value = |key: &str| {
        yaml.lines().find_map(|line| {
            let rest = line.strip_prefix(key)?.strip_prefix(':')?;
            Some(rest.trim().trim_matches(['"', '\'']).to_owned())
        })
    };
    let address = value("external-controller")?;
    let secret = value("secret")?;
    let plain = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_graphic());
    (address.starts_with("127.0.0.1:") && plain(&address) && plain(&secret))
        .then_some(Controller { address, secret })
}

/// Returns whether Mihomo confirmed that its TUN is disabled.
pub(crate) async fn disable_tun(config: &Path) -> bool {
    let Ok(yaml) = std::fs::read_to_string(config) else {
        return false;
    };
    let Some(controller) = controller(&yaml) else {
        return false;
    };
    matches!(
        tokio::time::timeout(REQUEST_TIMEOUT, request(&controller)).await,
        Ok(Ok(true))
    )
}

async fn request(controller: &Controller) -> std::io::Result<bool> {
    const BODY: &str = r#"{"tun":{"enable":false}}"#;
    let mut stream = TcpStream::connect(&controller.address).await?;
    let message = format!(
        "PATCH /configs HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BODY}",
        controller.address,
        controller.secret,
        BODY.len()
    );
    stream.write_all(message.as_bytes()).await?;
    let mut status = [0_u8; 12];
    stream.read_exact(&mut status).await?;
    Ok(&status[9..10] == b"2")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn only_a_loopback_controller_with_a_secret_is_used() {
        assert_eq!(
            controller("mode: rule\nexternal-controller: 127.0.0.1:19090\nsecret: abc\n"),
            Some(Controller {
                address: "127.0.0.1:19090".into(),
                secret: "abc".into(),
            })
        );
        assert_eq!(
            controller("external-controller: 10.0.0.1:1\nsecret: a\n"),
            None
        );
        assert_eq!(
            controller("external-controller: 127.0.0.1:1\n  secret: nested\n"),
            None
        );
    }

    #[tokio::test]
    async fn the_request_disables_the_tun_and_reads_the_answer() {
        for (status, expected) in [("204 No Content", true), ("401 Unauthorized", false)] {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
            let address = listener.local_addr().expect("address");
            let directory = tempfile::tempdir().expect("tempdir");
            let config = directory.path().join("config.yaml");
            std::fs::write(
                &config,
                format!("external-controller: {address}\nsecret: s3cret\n"),
            )
            .expect("config");
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut buffer = vec![0_u8; 1024];
                let size = stream.read(&mut buffer).await.expect("read");
                stream
                    .write_all(format!("HTTP/1.1 {status}\r\n\r\n").as_bytes())
                    .await
                    .expect("reply");
                String::from_utf8_lossy(&buffer[..size]).into_owned()
            });
            assert_eq!(disable_tun(&config).await, expected);
            let request = server.await.expect("server");
            assert!(request.starts_with("PATCH /configs HTTP/1.1\r\n"));
            assert!(request.contains("Authorization: Bearer s3cret"));
            assert!(request.ends_with(r#"{"tun":{"enable":false}}"#));
        }
    }
}
