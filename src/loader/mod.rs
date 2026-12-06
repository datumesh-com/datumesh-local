//! The loader interface (CONTRACT-memory-store.md section 2), as the table loader needs it (CONTRACT-table-import.md
//! T4, T6). Crate-private: the trait and its types move to datumesh-store with the memory core, unchanged.
//!
//! A table is a source. Its loader describes it, loads its rows as lean cells into a sink (streamed, never the whole
//! answer in memory), and takes its mark. Importing is loading everything and keeping it (the `table` module).

pub(crate) mod driver;
pub(crate) mod table;

/// The budget of the source requests of one run (CONTRACT-memory-store.md 8.2). An import runs under none.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SourceBudget {
    limit: Option<u64>,
    used: u64,
}

impl SourceBudget {
    /// A budget that never runs out (the import's).
    pub(crate) fn unlimited() -> SourceBudget {
        SourceBudget { limit: None, used: 0 }
    }

    /// Charges one request; refused (`Err` with the part's name) when the budget is spent.
    pub(crate) fn charge(&mut self) -> Result<(), SourceError> {
        self.used += 1;
        match self.limit {
            Some(l) if self.used > l => Err(SourceError::Budget("requests")),
            _ => Ok(()),
        }
    }
}

/// What a source can fail with (CONTRACT-memory-store.md 2.2, the table's share of it).
#[derive(Debug)]
pub(crate) enum SourceError {
    /// The source answered with no data: the detail word of `E_SOURCE_UNAVAILABLE` and what happened.
    Unavailable { detail: &'static str, message: String },
    /// The budget ran out (8.2), naming the part.
    Budget(&'static str),
    /// A table loader never writes its source (`take`).
    ReadOnly,
}

impl From<crate::loader::driver::Unavailable> for SourceError {
    fn from(u: crate::loader::driver::Unavailable) -> SourceError {
        SourceError::Unavailable { detail: u.detail, message: u.message }
    }
}

/// One row of a source, mapped to a lean cell (CONTRACT-memory-store.md 2.2, `LeanIn`): the cell's keys in the
/// function's argument order, its canonical value and its `asof`, and where the row is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeanCell {
    pub(crate) place: u64,
    pub(crate) keys: Vec<String>,
    pub(crate) value: String,
    pub(crate) asof: Option<String>,
    /// The value's text as read, when the canonical form changed it (T9.3).
    pub(crate) normalised: Option<String>,
}

/// A row that could not be mapped: its place, the source's column, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowError {
    pub(crate) place: u64,
    pub(crate) column: String,
    pub(crate) message: String,
}

/// What a sink answers after each row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    Stop,
}

/// The receiver of a load: each row as a lean cell or as a row error, in the source's order.
pub(crate) trait CellSink {
    fn row(&mut self, item: Result<LeanCell, RowError>) -> Result<Flow, SourceError>;
}

/// What a load read: the rows the source returned, and the rows whose value was empty (skipped, T9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Loaded {
    pub(crate) read: u64,
    pub(crate) skipped: u64,
}

/// The loader of one source (CONTRACT-memory-store.md 2.1). `fluff` and `take` keep the defaults that refuse: a table
/// loader serves no receipts (its cells are signed at once, CONTRACT-table-import.md T6) and never writes its source.
#[allow(dead_code)] // The interface the memory core will call; describe, load and mark are used here.
pub(crate) trait Loader {
    /// The source's description: its kind, columns, pushdown, the mark, and the function it is the cells of.
    fn describe(&self) -> Result<table::Described, SourceError>;

    /// The rows under `filter` and `limit`, mapped, streamed into `sink`.
    fn load(
        &self,
        filter: Option<&str>,
        limit: Option<u64>,
        sink: &mut dyn CellSink,
        budget: &mut SourceBudget,
    ) -> Result<Loaded, SourceError>;

    /// The mark: where a later run compares (T5).
    fn mark(&self) -> Result<String, SourceError>;

    /// Refused: a table is never written.
    fn take(&self) -> Result<(), SourceError> {
        Err(SourceError::ReadOnly)
    }
}
