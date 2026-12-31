//! The tables of a capture. Each struct is one table, and its fields are the
//! columns, so a producer fills every column or does not compile.
//!
//! Change `SCHEMA_VERSION` with any change here. `docs/observatory.adoc`
//! says what each column means.

/// `observatory/Pack.roc` reads captures of this version only.
pub const SCHEMA_VERSION: u32 = 4;

/// One value of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    Int(i64),
    Text(String),
}

/// A type that a column can hold.
pub trait Column {
    const SQL: &'static str;
    fn value(self) -> Value;
}

impl Column for u64 {
    const SQL: &'static str = "INTEGER NOT NULL";
    fn value(self) -> Value {
        Value::Int(i64::try_from(self).unwrap_or(i64::MAX))
    }
}

impl Column for &'static str {
    const SQL: &'static str = "TEXT NOT NULL";
    fn value(self) -> Value {
        Value::Text(self.to_owned())
    }
}

impl Column for String {
    const SQL: &'static str = "TEXT NOT NULL";
    fn value(self) -> Value {
        Value::Text(self)
    }
}

macro_rules! nullable {
    ($($of:ty: $sql:literal),*) => {$(
        /// `None` is a value that was not measured.
        impl Column for Option<$of> {
            const SQL: &'static str = $sql;
            fn value(self) -> Value {
                self.map_or(Value::Null, Column::value)
            }
        }
    )*};
}
nullable!(u64: "INTEGER", &'static str: "TEXT", String: "TEXT");

/// A record on its way to a sink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub family: Family,
    pub values: Vec<Value>,
}

macro_rules! tables {
    ($($(#[$about:meta])* $name:ident $table:literal {
        $($(#[$note:meta])* $field:ident: $kind:ty,)*
    })*) => {
        /// A table, and the unit in which a capture is complete or not.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Family { $($name),* }

        impl Family {
            pub const ALL: &[Self] = &[$(Self::$name),*];

            pub fn table(self) -> &'static str {
                match self { $(Self::$name => $table),* }
            }

            /// Each column's name and its SQL type.
            pub fn columns(self) -> &'static [(&'static str, &'static str)] {
                match self {
                    $(Self::$name => &[$((stringify!($field), <$kind as Column>::SQL)),*]),*
                }
            }
        }

        $($(#[$about])*
        #[derive(Clone, Debug)]
        pub struct $name { $($(#[$note])* pub $field: $kind),* }

        impl From<$name> for Row {
            fn from(record: $name) -> Self {
                Self { family: Family::$name, values: vec![$(record.$field.value()),*] }
            }
        })*
    };
}

tables! {
    /// What was recorded, and on what.
    Metadata "metadata" {
        key: &'static str,
        value: String,
    }

    /// Whether each measurement is whole. What the run can't measure is
    /// written when recording begins. The rest is written when it ends, so a
    /// capture without it is still being recorded or was cut short.
    MeasurementStatus "measurement_status" {
        family: &'static str,
        status: &'static str,
        reason: String,
        rows_recorded: u64,
        omitted: u64,
    }

    /// What recording itself cost.
    RecorderHealth "recorder_health" {
        id: u64,
        transactions: u64,
        rows_written: u64,
        /// The most rows that waited for the writer at once.
        queue_high_water: u64,
        writer_active_ns: u64,
    }

    /// One stretch of work on the page's thread, from what caused it to the
    /// end of its sync.
    Tick "ticks" {
        id: u64,
        cause: &'static str,
        start_ns: u64,
        end_ns: u64,
    }

    /// One call into the application and the batch it answered.
    Turn "turns" {
        id: u64,
        tick_id: u64,
        kind: &'static str,
        /// The kind of element that was acted on.
        element: Option<String>,
        /// What happened to it, such as `click`.
        event: Option<String>,
        node: Option<u64>,
        handler: Option<u64>,
        start_ns: u64,
        end_ns: u64,
        /// `complete`, or what cut it short, which also ended its tick:
        /// `crashed` in the application, or `faulted` on its commands.
        outcome: &'static str,
        /// The part spent inside the application.
        roc_ns: u64,
        /// The part spent on its commands. A crash leaves none to apply.
        apply_ns: Option<u64>,
        payload_bytes: u64,
        commands: Option<u64>,
        command_bytes: Option<u64>,
        /// Allocator calls and bytes on the page's thread during the turn.
        alloc_calls: Option<u64>,
        alloc_bytes: Option<u64>,
        free_calls: Option<u64>,
        free_bytes: Option<u64>,
    }

    /// The commands of one turn by opcode.
    Command "commands" {
        turn_id: u64,
        opcode: u64,
        name: &'static str,
        count: u64,
    }

    /// The view taking in what the turns of a tick changed.
    TreeSync "syncs" {
        id: u64,
        tick_id: u64,
        start_ns: u64,
        end_ns: u64,
    }

    /// What one sync took in.
    SyncWork "sync_work" {
        sync_id: u64,
        op: &'static str,
        count: u64,
    }

    /// One drawn frame, measured by the element that holds the application.
    Frame "frames" {
        id: u64,
        start_ns: u64,
        end_ns: u64,
        /// Making the elements.
        build_ns: u64,
        /// Asking for their layout.
        layout_request_ns: u64,
        /// Placing them, once layout is solved.
        prepaint_ns: u64,
        paint_ns: u64,
        /// Views that were drawn: the application's own and its parts. The
        /// others are replayed.
        views: u64,
        /// Parts that those views placed, drawn or replayed.
        parts: u64,
    }

    /// The elements that one frame made, by kind.
    FrameElement "frame_elements" {
        frame_id: u64,
        element: &'static str,
        count: u64,
    }

    /// The syncs whose changes a frame was the first to draw.
    FrameSync "frame_syncs" {
        frame_id: u64,
        sync_id: u64,
    }

    /// The life of a service request, as the session saw it.
    Effect "effects" {
        id: u64,
        turn_id: u64,
        at_ns: u64,
        event: &'static str,
        /// The request, which has one id from `requested` to `delivered`.
        request: Option<u64>,
        /// A request that waits for a slot has a ticket until it is sent.
        ticket: Option<u64>,
        /// The service's number for what is asked, and its name.
        kind: Option<u64>,
        service: Option<&'static str>,
        bytes: Option<u64>,
    }

    /// One worker job, from the request for it to its end.
    Job "jobs" {
        id: u64,
        /// The request that it answered, as in `effects`.
        request: u64,
        kind: u64,
        service: &'static str,
        asked_ns: u64,
        /// When it first had a thread, if it ever did.
        started_ns: Option<u64>,
        ended_ns: u64,
        /// Times that it left its thread to wait.
        waits: u64,
        /// Times that it gave way to another job.
        slices: u64,
        outcome: &'static str,
    }

    /// What the process used, sampled while recording.
    Sample "samples" {
        id: u64,
        at_ns: u64,
        resident_bytes: Option<u64>,
        peak_resident_bytes: Option<u64>,
        cpu_ns: Option<u64>,
    }

    /// What the application or the host said. Only its size is kept.
    Log "logs" {
        id: u64,
        at_ns: u64,
        kind: &'static str,
        bytes: u64,
    }

    /// The steps of a specification.
    SpecStep "spec_steps" {
        id: u64,
        line: Option<u64>,
        column: Option<u64>,
        step: &'static str,
        /// How the cost of the action before it may grow.
        declared: Option<&'static str>,
        start_ns: u64,
        end_ns: u64,
        /// Whether the host could carry it out. The tool judges the rest.
        outcome: &'static str,
    }

    /// The counts of the action before a `work` step.
    SpecWork "spec_work" {
        step_id: u64,
        counter: &'static str,
        count: u64,
    }
}

const INDEXES: &str = "\
CREATE INDEX turns_by_tick ON turns (tick_id);
CREATE INDEX commands_by_turn ON commands (turn_id);
CREATE INDEX syncs_by_tick ON syncs (tick_id);
CREATE INDEX sync_work_by_sync ON sync_work (sync_id);
CREATE INDEX frame_elements_by_frame ON frame_elements (frame_id);
CREATE INDEX frame_syncs_by_frame ON frame_syncs (frame_id);
CREATE INDEX effects_by_request ON effects (request);
CREATE INDEX effects_by_ticket ON effects (ticket) WHERE ticket IS NOT NULL;
CREATE INDEX effects_by_turn ON effects (turn_id);
CREATE INDEX jobs_by_request ON jobs (request);
CREATE INDEX spec_work_by_step ON spec_work (step_id);
";

/// The statements that make an empty capture.
pub fn schema() -> String {
    let mut out = String::new();
    for family in Family::ALL {
        let columns: Vec<String> = family
            .columns()
            .iter()
            .map(|(name, kind)| match *name {
                "id" => "id INTEGER PRIMARY KEY".to_owned(),
                _ => format!("\"{name}\" {kind}"),
            })
            .collect();
        out.push_str(&format!(
            "CREATE TABLE {} ({});\n",
            family.table(),
            columns.join(", ")
        ));
    }
    out.push_str(INDEXES);
    out
}
