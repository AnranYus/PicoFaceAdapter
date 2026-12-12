use prost::Message;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::proto::IpcEnvelope;

pub const MAX_IPC_FRAME_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("zero-length frame")]
    EmptyFrame,
    #[error("frame length {0} exceeds max {MAX_IPC_FRAME_BYTES}")]
    FrameTooLarge(usize),
    #[error("protobuf decode error: {0}")]
    Decode(#[from] prost::DecodeError),
}

pub async fn read_envelope<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<IpcEnvelope>, IpcError> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(IpcError::Io(e)),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 {
        return Err(IpcError::EmptyFrame);
    }
    if len > MAX_IPC_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge(len));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    let env = IpcEnvelope::decode(payload.as_slice())?;
    Ok(Some(env))
}

pub fn spawn_envelope_reader<R>(mut reader: R) -> mpsc::Receiver<Result<IpcEnvelope, IpcError>>
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(async move {
        loop {
            let res = tokio::select! {
                _ = tx.closed() => break,
                res = read_envelope(&mut reader) => res,
            };
            match res {
                Ok(Some(env)) => {
                    if tx.send(Ok(env)).await.is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    break;
                }
            }
        }
    });
    rx
}

pub async fn write_envelope<W: AsyncWrite + Unpin>(
    writer: &mut W,
    env: &IpcEnvelope,
) -> Result<(), IpcError> {
    let len = env.encoded_len();
    if len > MAX_IPC_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge(len));
    }
    let mut frame = Vec::with_capacity(4 + len);
    frame.extend_from_slice(&(len as u32).to_le_bytes());
    env.encode(&mut frame)
        .expect("Vec has enough capacity for the encoded envelope");
    writer.write_all(&frame).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn envelope(id: u64) -> IpcEnvelope {
        IpcEnvelope {
            request_id: id,
            body: None,
        }
    }

    #[tokio::test]
    async fn reader_task_survives_select_between_header_and_payload() {
        let (mut client, server) = tokio::io::duplex(64 * 1024);
        let mut rx = spawn_envelope_reader(server);

        let payload = envelope(7).encode_to_vec();
        client
            .write_all(&(payload.len() as u32).to_le_bytes())
            .await
            .unwrap();
        tokio::select! {
            r = rx.recv() => panic!("completed early: {r:?}"),
            _ = tokio::time::sleep(Duration::from_millis(20)) => {}
        }
        client.write_all(&payload).await.unwrap();
        write_envelope(&mut client, &envelope(8)).await.unwrap();

        assert_eq!(rx.recv().await.unwrap().unwrap().request_id, 7);
        assert_eq!(rx.recv().await.unwrap().unwrap().request_id, 8);
        drop(client);
        assert!(rx.recv().await.is_none(), "clean EOF closes the channel");
    }

    #[tokio::test]
    async fn reader_task_reports_framing_errors_once() {
        let (mut client, server) = tokio::io::duplex(1024);
        let mut rx = spawn_envelope_reader(server);
        client.write_all(&0u32.to_le_bytes()).await.unwrap();
        assert!(matches!(rx.recv().await, Some(Err(IpcError::EmptyFrame))));
        assert!(rx.recv().await.is_none());
    }
}
