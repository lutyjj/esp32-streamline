//! The connection to the bridge, opened when there is something to send.

use std::io::Write;

use super::effects::{PacketSink, SendFailed};

/// Opens the one kind of connection that the settings chose at boot. There is no
/// other kind to fall back to.
pub trait Connector {
    type Connection: Write;

    fn connect(&mut self) -> Result<Self::Connection, SendFailed>;
}

/// Connects at the first send, and again after a failed one.
pub struct ReconnectingSink<C: Connector> {
    connector: C,
    connection: Option<C::Connection>,
    /// No batch went through this connection yet.
    fresh: bool,
}

impl<C: Connector> ReconnectingSink<C> {
    pub const fn new(connector: C) -> Self {
        Self {
            connector,
            connection: None,
            fresh: false,
        }
    }
}

impl<C: Connector> PacketSink for ReconnectingSink<C> {
    fn send(
        &mut self,
        bytes: &[u8],
        ready: impl FnOnce() -> bool,
    ) -> Result<Option<bool>, SendFailed> {
        let connection = if let Some(connection) = &mut self.connection {
            connection
        } else {
            self.fresh = true;
            self.connection.insert(self.connector.connect()?)
        };
        if !ready() {
            return Ok(None);
        }
        if let Err(error) = connection.write_all(bytes) {
            self.disconnect();
            return Err(SendFailed::network(error));
        }
        Ok(Some(std::mem::take(&mut self.fresh)))
    }

    fn disconnect(&mut self) {
        self.connection = None;
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, io};

    use super::*;

    /// How each write ends: with the most bytes it takes, or not.
    type Writes = VecDeque<io::Result<usize>>;
    const ALL: usize = usize::MAX;

    struct ScriptedConnector {
        script: VecDeque<Result<Writes, SendFailed>>,
        attempts: usize,
    }

    struct ScriptedConnection {
        writes: Writes,
        sent: Vec<u8>,
    }

    impl Write for ScriptedConnection {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let most = self.writes.pop_front().expect("a scripted write")?;
            self.sent.write(&bytes[..bytes.len().min(most)])
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Connector for ScriptedConnector {
        type Connection = ScriptedConnection;

        fn connect(&mut self) -> Result<ScriptedConnection, SendFailed> {
            self.attempts += 1;
            let writes = self.script.pop_front().expect("a scripted connection")?;
            Ok(ScriptedConnection {
                writes,
                sent: Vec::new(),
            })
        }
    }

    fn sink<const N: usize>(
        script: [Result<Writes, SendFailed>; N],
    ) -> ReconnectingSink<ScriptedConnector> {
        ReconnectingSink::new(ScriptedConnector {
            script: script.into(),
            attempts: 0,
        })
    }

    fn closed() -> io::Error {
        io::ErrorKind::ConnectionReset.into()
    }

    #[test]
    fn a_batch_arrives_whole_when_the_socket_takes_it_in_parts() {
        let mut sink = sink([Ok([Ok(2), Ok(1), Ok(ALL)].into())]);

        assert_eq!(sink.send(b"a batch", || true).ok(), Some(Some(true)));
        assert_eq!(sink.connection.expect("open").sent, b"a batch");
    }

    #[test]
    fn a_good_connection_is_kept_and_a_failed_one_replaced() {
        let mut sink = sink([
            Ok([Ok(ALL), Ok(ALL), Err(closed())].into()),
            Ok([Ok(ALL)].into()),
        ]);

        assert_eq!(sink.send(b"one", || true).ok(), Some(Some(true)));
        assert_eq!(sink.send(b"two", || true).ok(), Some(Some(false)));
        let failure = sink.send(b"three", || true).expect_err("a closed bridge");
        assert!(!failure.secure_handshake);
        assert_eq!(failure.cause, closed().to_string());
        assert_eq!(sink.send(b"four", || true).ok(), Some(Some(true)));
        assert_eq!(sink.connector.attempts, 2);
    }

    #[test]
    fn a_refused_batch_keeps_its_connection_and_stays_the_first() {
        let mut sink = sink([Ok([Ok(ALL)].into())]);

        assert_eq!(sink.send(b"expired", || false).ok(), Some(None));
        assert_eq!(sink.send(b"fresh", || true).ok(), Some(Some(true)));
        assert_eq!(sink.connector.attempts, 1);
    }

    #[test]
    fn admission_runs_after_the_connection_is_open() {
        let mut sink = sink([Err(SendFailed::handshake(closed()))]);

        let failure = sink.send(b"one", || unreachable!("nothing to send through"));

        assert!(failure.is_err_and(|failure| failure.secure_handshake));
    }

    #[test]
    fn a_disconnected_sink_connects_again() {
        let mut sink = sink([Ok([Ok(ALL)].into()), Ok([Ok(ALL)].into())]);

        assert_eq!(sink.send(b"one", || true).ok(), Some(Some(true)));
        sink.disconnect();
        assert_eq!(sink.send(b"two", || true).ok(), Some(Some(true)));
        assert_eq!(sink.connector.attempts, 2);
    }
}
