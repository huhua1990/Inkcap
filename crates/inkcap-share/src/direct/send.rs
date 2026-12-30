use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::stream;
use http_body_util::{BodyExt, Full, Limited, StreamBody};
use hyper::{
    body::{Body, Bytes, Frame},
    client::conn::http1,
    header::{CONTENT_LENGTH, CONTENT_TYPE, HOST},
    Request, StatusCode,
};
use hyper_util::rt::TokioIo;
use std::{io, time::Duration};
use tokio::{io::AsyncReadExt, net::TcpSocket, sync::watch, time};

const CHUNK: usize = 128 * 1024;
const STALL: Duration = Duration::from_secs(60);

pub(super) async fn send(
    shared: Arc<Shared>,
    peer: crate::discovery::Peer,
    item: Arc<Item>,
    id: String,
) -> Result<(), String> {
    let local = shared.state.lock().unwrap().endpoint.ip;
    let text = item.kind == "text";
    let offer = Offer {
        target: peer.id.clone(),
        sender: shared.host.clone(),
        name: if text {
            "文字".into()
        } else {
            item.name.clone()
        },
        size: item.byte_size,
        text,
    };
    let json = serde_json::to_vec(&offer).map_err(|e| e.to_string())?;
    let request = Request::post("/api/direct/offer")
        .header(HOST, peer.addr.to_string())
        .header("x-inkcap-direct", "1")
        .header(CONTENT_TYPE, "application/json")
        .header(CONTENT_LENGTH, json.len())
        .body(Full::new(Bytes::from(json)))
        .map_err(|e| e.to_string())?;
    let token = time::timeout(Duration::from_secs(40), post(peer.addr, local, request, 22))
        .await
        .map_err(|_| "等待对方确认超时")??;
    if !matches!(URL_SAFE_NO_PAD.decode(&token), Ok(bytes) if bytes.len() == 16) {
        return Err("对方返回的传输令牌无效".into());
    }

    let size = item.byte_size;
    let (progress, mut remaining) = watch::channel(size);
    let upload = async {
        let file = match &item.source {
            Source::Text(_) => None,
            Source::File(..) => {
                let source = item.clone();
                let file = shared
                    .tasks
                    .spawn_blocking(move || archive::open_source(&source))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                Some(tokio::fs::File::from_std(file))
            }
        };
        let chunks = stream::try_unfold(
            (file, size, item, shared, id, progress),
            |(mut file, left, item, shared, id, progress)| async move {
                if left == 0 {
                    return Ok::<_, io::Error>(None);
                }
                let amount = left.min(CHUNK as u64) as usize;
                let bytes = if let Some(file) = &mut file {
                    let mut buffer = vec![0; amount];
                    file.read_exact(&mut buffer).await?;
                    Bytes::from(buffer)
                } else {
                    let Source::Text(value) = &item.source else {
                        unreachable!()
                    };
                    let start = (item.byte_size - left) as usize;
                    Bytes::copy_from_slice(&value.as_bytes()[start..start + amount])
                };
                shared.direct_advance(&id, amount);
                let left = left - amount as u64;
                progress.send_replace(left);
                Ok(Some((
                    Frame::data(bytes),
                    (file, left, item, shared, id, progress),
                )))
            },
        );
        let request = Request::post("/api/direct/send")
            .header(HOST, peer.addr.to_string())
            .header("x-inkcap-direct", "1")
            .header("x-inkcap-token", token.as_ref())
            .header(CONTENT_LENGTH, size)
            .body(StreamBody::new(chunks))
            .map_err(|e| e.to_string())?;
        post(peer.addr, local, request, 0).await
    };
    tokio::pin!(upload);
    loop {
        tokio::select! {
            result = &mut upload => {
                result?;
                return if *remaining.borrow() == 0 {
                    Ok(())
                } else {
                    Err("对方提前结束传输".into())
                };
            }
            Ok(()) = remaining.changed() => continue,
            _ = time::sleep(STALL) => return Err("发送超时".into()),
        }
    }
}

pub(crate) async fn post<B>(
    addr: std::net::SocketAddr,
    local: std::net::Ipv4Addr,
    request: Request<B>,
    response_limit: usize,
) -> Result<Bytes, String>
where
    B: Body<Data = Bytes> + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let discovery = request.uri().path() == "/api/direct/hello";
    let socket = TcpSocket::new_v4().map_err(|e| e.to_string())?;
    socket.bind((local, 0).into()).map_err(|e| e.to_string())?;
    let socket = socket.connect(addr).await.map_err(|e| {
        if discovery {
            format!("无法连接，请核对对方互传面板的地址和端口（{e}）")
        } else {
            e.to_string()
        }
    })?;
    let (mut sender, connection) = http1::handshake(TokioIo::new(socket))
        .await
        .map_err(|e| e.to_string())?;
    let exchange = async {
        let response = sender
            .send_request(request)
            .await
            .map_err(|e| e.to_string())?;
        if response.status() != StatusCode::OK {
            if discovery {
                return Err(match response.status() {
                    StatusCode::NOT_FOUND => {
                        "对方不支持手动添加，请核对端口或更新对方的 Inkcap".into()
                    }
                    StatusCode::GONE => "请打开对方的互传面板，并在设置中开启「允许发现」".into(),
                    StatusCode::FORBIDDEN => {
                        "对方拒绝了发现请求，请检查双方是否选择了同一子网的地址".into()
                    }
                    status => format!("设备发现失败（{status}）"),
                });
            }
            return Err(match response.status() {
                StatusCode::FORBIDDEN => "对方已拒绝或确认超时".into(),
                StatusCode::GONE => "对方已停止接收，请重新选择设备".into(),
                StatusCode::TOO_MANY_REQUESTS => "对方接收队列已满，请稍后重试".into(),
                StatusCode::PAYLOAD_TOO_LARGE => "超过对方的接收大小限制".into(),
                StatusCode::INSUFFICIENT_STORAGE => "对方存储空间或会话容量不足".into(),
                status => format!("直传失败（{status}）"),
            });
        }
        if response_limit == 0 {
            return Ok(Bytes::new());
        }
        Limited::new(response.into_body(), response_limit)
            .collect()
            .await
            .map(|body| body.to_bytes())
            .map_err(|e| e.to_string())
    };
    // Drive the socket inline so dropping the transfer also closes the connection.
    tokio::pin!(exchange);
    tokio::select! {
        result = &mut exchange => result,
        result = connection => {
            result.map_err(|e| e.to_string())?;
            exchange.await
        }
    }
}
