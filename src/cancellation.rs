//! Cooperative cancellation: completed atomic commits remain successful.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
#[derive(Clone, Default, Debug)]
pub struct CancellationToken(Arc<AtomicBool>);
impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<(), String> {
        if self.is_cancelled() {
            Err("Operation cancelled.".into())
        } else {
            Ok(())
        }
    }
}
/// Check between encoder writes as well as between export stages.
pub(crate) struct CancelWriter<'a, W> {
    pub writer: W,
    pub token: &'a CancellationToken,
}
impl<W: std::io::Write> std::io::Write for CancelWriter<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.token.check().map_err(std::io::Error::other)?;
        self.writer.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.token.check().map_err(std::io::Error::other)?;
        self.writer.flush()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn cancellation_is_shared_and_prevents_further_encoder_writes() {
        let token = CancellationToken::default();
        let worker = token.clone();
        let mut bytes = vec![];
        let mut writer = CancelWriter {
            writer: &mut bytes,
            token: &worker,
        };
        writer.write_all(b"kept").unwrap();
        token.cancel();
        assert!(writer.write_all(b"discarded").is_err());
        assert!(worker.check().is_err());
        assert_eq!(bytes, b"kept");
    }
}
