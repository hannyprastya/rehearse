use crate::Event;

/// Something that turns the core's events into an output: a file, a
/// report, the console. Sinks see every event, in order.
pub trait Sink: Send + Sync + std::fmt::Debug {
    fn event(&mut self, event: &Event) -> std::io::Result<()>;
    /// The run is over: write what is left.
    fn finish(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
