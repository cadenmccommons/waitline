//! The compiled model: the contract between `lang` (source text -> `Model`) and
//! `engine` (`Model` -> results). `lang` guarantees every index in a `Model` is in
//! range and every rule in docs/reference.md and docs/semantics.md that can be
//! checked before a run has been checked. All times are in the model's time unit.

/// Index into `Model::code`.
pub type Pc = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    Seconds,
    Minutes,
    Hours,
    Days,
}

impl TimeUnit {
    /// Short name used in output: "s", "min", "h", "d".
    pub fn name(self) -> &'static str {
        match self {
            TimeUnit::Seconds => "s",
            TimeUnit::Minutes => "min",
            TimeUnit::Hours => "h",
            TimeUnit::Days => "d",
        }
    }

    pub fn seconds(self) -> f64 {
        match self {
            TimeUnit::Seconds => 1.0,
            TimeUnit::Minutes => 60.0,
            TimeUnit::Hours => 3600.0,
            TimeUnit::Days => 86400.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub unit: TimeUnit,
    /// `let` names with their final values (after `--set` overrides), in source order.
    pub params: Vec<(String, f64)>,
    pub resources: Vec<Resource>,
    /// `arrive` blocks, in source order.
    pub sources: Vec<Source>,
    /// Named processes and their entry points, in source order (for trace output).
    pub processes: Vec<(String, Pc)>,
    /// Every step of every block, flattened. Control never runs off the end of a
    /// block: `lang` appends `Op::Leave { exit: 0 }` where a block falls through.
    pub code: Vec<Instr>,
    /// `leave` labels. Index 0 is always "done".
    pub exits: Vec<String>,
    /// Entity attribute names; an entity carries one f64 slot per name, initially 0.
    pub attrs: Vec<String>,
    /// `record` statistic names.
    pub records: Vec<String>,
    /// Source line (1-based) of each random call site. Site numbers are indexes
    /// into this list and are assigned in source order.
    pub sites: Vec<u32>,
    pub run: RunSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resource {
    pub name: String,
    pub capacity: Capacity,
    /// Ties within a priority level are served last-come-first-served.
    pub lifo: bool,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Capacity {
    Fixed(u32),
    /// Values are whole numbers stored as f64.
    Schedule(Table),
}

/// A step function of time. `points` is non-empty, times strictly increase and the
/// first time is 0. With `period` the function repeats (`period` > last time);
/// without it the last value holds forever.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub points: Vec<(f64, f64)>,
    pub period: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub name: String,
    pub arrivals: Arrivals,
    pub limit: Option<u64>,
    pub until: Option<f64>,
    /// First step of the entity's process.
    pub entry: Pc,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Arrivals {
    /// `every gap [first t]`. Neither expression reads attributes or `Age`.
    Every { gap: Expr, first: Option<Expr> },
    /// `rate { ... }`: rates are arrivals per model time unit. `site` is the stream
    /// used for thinning.
    Rate { table: Table, site: u32 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunSpec {
    /// `run D [warmup W]`
    For {
        length: f64,
        warmup: f64,
        reps: u32,
        seed: u64,
    },
    /// `run until done`
    UntilDone { reps: u32, seed: u64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Instr {
    pub op: Op,
    /// Source line (1-based) of the step.
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Seize {
        res: u16,
        qty: u32,
        priority: Expr,
        maxwait: Option<MaxWait>,
    },
    Delay(Expr),
    Release {
        res: u16,
        qty: u32,
    },
    Set {
        attr: u16,
        value: Expr,
    },
    Record {
        record: u16,
        value: Expr,
    },
    /// Draw u in [0, 1) from `site`; jump to the first arm whose cumulative
    /// probability exceeds u, or to `otherwise`.
    Branch {
        site: u32,
        arms: Vec<(f64, Pc)>,
        otherwise: Pc,
    },
    /// Jump to `target` when `cond` evaluates to 0; otherwise fall through.
    JumpIfNot {
        cond: Expr,
        target: Pc,
    },
    Jump(Pc),
    Leave {
        exit: u16,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaxWait {
    pub wait: Expr,
    /// Where the entity continues if it gives up.
    pub on_timeout: Pc,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Attr(u16),
    Now,
    Age,
    Queue(u16),
    Busy(u16),
    Idle(u16),
    CapacityOf(u16),
    /// Entities of source `n` currently in the system.
    Wip(u16),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    /// A long left-associated chain `((first op a) op b) ...`, kept flat so deep recursion is not
    /// needed to evaluate or drop it. Same results as the nested `Bin`s, with the same short-cuts.
    Fold(Box<Expr>, Vec<(BinOp, Expr)>),
    Call(Func, Vec<Expr>),
    Draw {
        site: u32,
        dist: Dist,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    Min,
    Max,
    Abs,
    Floor,
    Ceil,
    Round,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Dist {
    Exp {
        mean: Box<Expr>,
    },
    Uniform {
        lo: Box<Expr>,
        hi: Box<Expr>,
    },
    Tri {
        lo: Box<Expr>,
        mode: Box<Expr>,
        hi: Box<Expr>,
    },
    Normal {
        mean: Box<Expr>,
        sd: Box<Expr>,
    },
    Lognormal {
        mean: Box<Expr>,
        sd: Box<Expr>,
    },
    Erlang {
        mean: Box<Expr>,
        k: Box<Expr>,
    },
    Gamma {
        shape: Box<Expr>,
        scale: Box<Expr>,
    },
    Weibull {
        shape: Box<Expr>,
        scale: Box<Expr>,
    },
    /// `weights` are positive and already normalised to sum to 1.
    Pick {
        values: Vec<Expr>,
        weights: Vec<f64>,
    },
}
