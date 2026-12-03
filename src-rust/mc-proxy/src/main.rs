use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

use mc_proxy::{ProxyDispatcher, ProxyRequest};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::init();

    let addr = "0.0.0.0:8080";
    let listener = TcpListener::bind(addr).await?;
    log::info!("mc-proxy listening on {}", addr);

    let dispatcher = Arc::new(Mutex::new(ProxyDispatcher::new()));

    loop {
        let (socket, peer) = listener.accept().await?;
        let dispatcher = Arc::clone(&dispatcher);

        tokio::spawn(async move {
            if let Err(err) = handle_connection(socket, dispatcher).await {
                log::error!("connection {} failed: {}", peer, err);
            }
        });
    }
}

async fn handle_connection(
    mut socket: TcpStream,
    dispatcher: Arc<Mutex<ProxyDispatcher>>,
) -> anyhow::Result<()> {
    loop {
        let mut len_buf = [0u8; 4];
        if socket.read_exact(&mut len_buf).await.is_err() {
            return Ok(());
        }
        let len = u32::from_le_bytes(len_buf) as usize;
        if len == 0 {
            continue;
        }

        let mut payload = vec![0u8; len];
        if socket.read_exact(&mut payload).await.is_err() {
            return Ok(());
        }

        let request: ProxyRequest = match bincode::deserialize(&payload) {
            Ok(req) => req,
            Err(err) => {
                let response = mc_proxy::ProxyResponse::Error(format!("invalid request: {}", err));
                write_response(&mut socket, &response).await?;
                continue;
            }
        };

        let response = {
            let mut d = dispatcher.lock().await;
            d.handle_request(request)
        };

        write_response(&mut socket, &response).await?;
    }
}

async fn write_response(
    socket: &mut TcpStream,
    response: &mc_proxy::ProxyResponse,
) -> anyhow::Result<()> {
    let data = bincode::serialize(response)?;
    let len = (data.len() as u32).to_le_bytes();
    socket.write_all(&len).await?;
    socket.write_all(&data).await?;
    socket.flush().await?;
    Ok(())
}
