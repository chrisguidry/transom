//! A proxy in front of transom that answers POSTs with 503 for a while,
//! and passes on everything else, so the feed stays open meanwhile.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

const UNAVAILABLE: &[u8] =
    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

pub struct Failing {
    pub url: Url,
    failing: Arc<AtomicBool>,
}

impl Failing {
    /// Starts a proxy to `server` that fails each POST until `mend`. It
    /// runs until the test's runtime stops.
    pub async fn before(server: &Url) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let address = format!("127.0.0.1:{}", server.port().unwrap());
        let failing = Arc::new(AtomicBool::new(true));
        let fails = failing.clone();
        tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await.unwrap();
                tokio::spawn(pass(client, address.clone(), fails.clone()));
            }
        });
        Self { url, failing }
    }

    /// Lets every POST through from now on.
    pub fn mend(&self) {
        self.failing.store(false, Ordering::Relaxed);
    }
}

/// Passes on the one request `client` makes. The server is asked to close
/// the connection after it, so the next request comes on a new one, and
/// each is looked at.
async fn pass(client: TcpStream, address: String, failing: Arc<AtomicBool>) {
    let mut client = BufReader::new(client);
    let mut head = String::new();
    while client.read_line(&mut head).await.unwrap() > 2 {}
    if head.starts_with("POST") && failing.load(Ordering::Relaxed) {
        let _ = client.write_all(UNAVAILABLE).await;
        return;
    }
    let mut server = TcpStream::connect(address).await.unwrap();
    let head = head.trim_end().to_owned() + "\r\nConnection: close\r\n\r\n";
    server.write_all(head.as_bytes()).await.unwrap();
    let _ = copy_bidirectional(&mut client, &mut server).await;
}
