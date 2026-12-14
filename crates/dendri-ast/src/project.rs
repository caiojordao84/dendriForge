//! Multi-board `.toml` project model, OBs/POUs, modules, libraries, packs, and assumptions
//! (`01-asl-ir-and-project-schema.md` §2.4–§2.5, §5–§6).

use crate::comment::Comment;
use crate::ident::NodeId;
use crate::numeric::ChannelRange;
use crate::stmt::Stmt;
use crate::types::{AccessModifier, DataDecl, TypeDecl, TypeRef};
use crate::visual::{LadderNetwork, SfcChart};
use dendri_span::Span;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Supported Wave 1–3 authoring language views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthoringLanguage {
    Asl,
    Cpp,
    St,
    Ladder,
    Sfc,
    Micropython,
    Rust,
}

impl AuthoringLanguage {
    /// Canonical lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asl => "asl",
            Self::Cpp => "cpp",
            Self::St => "st",
            Self::Ladder => "ladder",
            Self::Sfc => "sfc",
            Self::Micropython => "micropython",
            Self::Rust => "rust",
        }
    }
}

/// Non-exhaustive per-board execution model (`01` §5, `02` §2.2, `DEF-005`).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionKind {
    Cooperative,
    PlcScan,
}

/// Hardware I/O pin direction/domain kind (`01` §2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareKind {
    DigitalIn,
    DigitalOut,
    DigitalBidirectional,
    AnalogIn,
    AnalogOut,
    PwmOut,
    BusPin,
}

/// Internal pull resistor configuration (`01` §2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullMode {
    #[default]
    None,
    PullUp,
    PullDown,
}

/// Hardware I/O Tag Table entry (`[[boards.program.hardware]]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HardwareBinding {
    pub id: NodeId,
    pub label: String,
    pub pin: String,
    pub kind: HardwareKind,
    #[serde(default)]
    pub pull: PullMode,
    #[serde(default)]
    pub active_low: bool,
    /// Required for `AnalogIn`, `AnalogOut`, `PwmOut`: codec ID from the board profile.
    #[serde(default)]
    pub codec: Option<String>,
    /// Required for `AnalogIn`, `AnalogOut`: physical signal range & live-zero metadata.
    #[serde(default)]
    pub range: Option<ChannelRange>,
    #[serde(skip)]
    pub span: Span,
}

/// Hardware interrupt edge trigger (`OB_HW_INT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptEdge {
    Rising,
    Falling,
    Change,
    Low,
    High,
}

/// Organization Block (OB) classification (`01` §2.5, ADR-018).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ObKind {
    Startup,
    Main,
    CyclicInt {
        period_us: u64,
    },
    HwInt {
        pin_label: String,
        edge: InterruptEdge,
        priority: u8,
    },
    CommEvent {
        bus_id: String,
    },
}

/// POU classification (`OB`, stateless `FC`, stateful `FB`, or `asl-oop@1` FB `Method`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "pou_kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PouKind {
    Ob {
        ob: ObKind,
    },
    Fc {
        return_type: TypeRef,
    },
    Fb,
    /// IEC 61131-3 3rd-edition FB method bound to `owner_fb` (`asl-oop@1`, closes `DEF-004`).
    Method {
        owner_fb: String,
        #[serde(default)]
        access: AccessModifier,
        #[serde(default = "default_method_return_type")]
        return_type: TypeRef,
    },
}

const fn default_method_return_type() -> TypeRef {
    TypeRef::Void
}

/// Parameter direction for `FC` / `FB` declarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamDirection {
    In,
    InOut,
    Out,
}

/// Typed parameter declaration on a POU (`FC`, `FB`, or `Method`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamDecl {
    pub name: String,
    pub direction: ParamDirection,
    pub ty: TypeRef,
    /// Optional canonical literal default value (`"1000"`, `"false"`, `"1.5"`, `"\"OK\""`)
    /// for trailing optional arguments across Python, C++, IEC ST, and Rust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
}

impl ParamDecl {
    /// Parses `default_value` into a typed [`crate::Literal`] when present and well-formed.
    #[must_use]
    pub fn parse_default_literal(&self) -> Option<crate::Literal> {
        let raw = self.default_value.as_deref()?.trim();
        if raw.eq_ignore_ascii_case("true") {
            return Some(crate::Literal::Bool(true));
        }
        if raw.eq_ignore_ascii_case("false") {
            return Some(crate::Literal::Bool(false));
        }
        if let Some(stripped) = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        {
            return Some(crate::Literal::String(stripped.to_owned()));
        }
        if let Ok(i) = raw.parse::<i128>() {
            return Some(crate::Literal::Int(i));
        }
        if let Ok(f) = raw.parse::<f64>() {
            return Some(crate::Literal::Float(f));
        }
        None
    }

    /// Formats a [`crate::Literal`] into the canonical `default_value` string form.
    #[must_use]
    pub fn format_default_literal(lit: &crate::Literal) -> Option<String> {
        match lit {
            crate::Literal::Bool(b) => Some(if *b { "true" } else { "false" }.to_owned()),
            crate::Literal::Int(i) => Some(i.to_string()),
            crate::Literal::Float(f) => Some(format!("{f}")),
            crate::Literal::String(s) => Some(format!("\"{s}\"")),
            crate::Literal::TimeUs(_) => None,
        }
    }
}

/// First-class structural POU body (`01` §2.5, ADR-026).
#[derive(Debug, Clone, PartialEq)]
pub enum PouBody {
    Statements(Vec<Stmt>),
    Network(LadderNetwork),
    Chart(SfcChart),
}

/// Single Program Organization Unit (`[[boards.program.pous]]`).
#[derive(Debug, Clone, PartialEq)]
pub struct Pou {
    pub id: NodeId,
    pub name: String,
    pub kind: PouKind,
    pub preferred_view: Option<AuthoringLanguage>,
    pub params: Vec<ParamDecl>,
    pub locals: Vec<DataDecl>,
    pub body: PouBody,
    pub span: Span,
}

/// Fidelity tier for three-level `Foreign` constructs (`01` §6.2, ADR-028).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ForeignFidelity {
    /// Preserved verbatim for lossless same-language round-trips.
    F0,
    /// Signatures/types declared by a hash-locked `pack.toml`.
    F1,
    /// Modeled by an ASL reference implementation or native physics/bus model.
    F2,
}

/// Simulation policy recorded in `[[boards.assumptions]]` for an unmodeled `Foreign` node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssumptionPolicy {
    NoEffect,
    ReturnValue,
    UserModel,
}

/// Explicit, auditable simulation assumption (`[[boards.assumptions]]`, `WARN_ASSUMPTION_ACTIVE`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assumption {
    pub node: NodeId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr_ordinal: Option<u32>,
    pub policy: AssumptionPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub note: String,
    #[serde(skip)]
    pub span: Span,
}

/// Embedded project module (`[[boards.program.modules]]`, `01` §6.1 & §6.3).
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleDecl {
    pub id: NodeId,
    pub name: String,
    pub imports: Vec<String>,
    pub exports: Vec<String>,
    pub types: Vec<TypeDecl>,
    pub data: Vec<DataDecl>,
    pub pous: Vec<Pou>,
    pub span: Span,
}

/// Sole executable ASL program for a board (`[boards.program]`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BoardProgram {
    pub imports: Vec<String>,
    pub hardware: Vec<HardwareBinding>,
    pub types: Vec<TypeDecl>,
    pub data: Vec<DataDecl>,
    pub modules: Vec<ModuleDecl>,
    pub pous: Vec<Pou>,
}

impl BoardProgram {
    /// Finds the first declaration that needs a target representation for TEMPLATE.
    #[must_use]
    pub fn template_type_span(&self) -> Option<Span> {
        fn find(types: &[TypeDecl], data: &[DataDecl], pous: &[Pou]) -> Option<Span> {
            data.iter()
                .find(|decl| decl.ty.uses_template())
                .map(|decl| decl.span)
                .or_else(|| {
                    types.iter().find_map(|ty| match ty {
                        TypeDecl::Struct { fields, span, .. }
                            if fields.iter().any(|field| field.ty.uses_template()) =>
                        {
                            Some(*span)
                        }
                        TypeDecl::Interface { methods, span, .. }
                            if methods.iter().any(|method| {
                                method.return_type.uses_template()
                                    || method.params.iter().any(|param| param.ty.uses_template())
                            }) =>
                        {
                            Some(*span)
                        }
                        _ => None,
                    })
                })
                .or_else(|| {
                    pous.iter().find_map(|pou| {
                        let has_template = pou.params.iter().any(|param| param.ty.uses_template())
                            || pou.locals.iter().any(|local| local.ty.uses_template())
                            || matches!(&pou.kind, PouKind::Fc { return_type }
                            | PouKind::Method { return_type, .. } if return_type.uses_template());
                        has_template.then_some(pou.span)
                    })
                })
        }
        find(&self.types, &self.data, &self.pous).or_else(|| {
            self.modules
                .iter()
                .find_map(|module| find(&module.types, &module.data, &module.pous))
        })
    }
}

/// Canvas placement geometry for a board or component instance.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardLayout {
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub rotation: u16,
    #[serde(default)]
    pub mirror_x: bool,
    #[serde(default)]
    pub mirror_y: bool,
}

/// Preserved source EOL style for same-language emission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EolStyle {
    #[default]
    Lf,
    Crlf,
}

/// Optional NON-EXECUTABLE presentation metadata (`[boards.presentation]` — NEVER comments!).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardPresentation {
    #[serde(default)]
    pub eol_style: EolStyle,
    /// Optional blank-line spacing hint (`0..=2`) per `NodeId`.
    #[serde(default)]
    pub blank_lines_before: BTreeMap<NodeId, u8>,
    /// Multi-file user source layout map (`NodeId` -> relative file path, e.g. `"motor_ctrl.h"`).
    #[serde(default)]
    pub origin_files: BTreeMap<NodeId, String>,
    /// Optional visual coordinates `(x, y)` for GRAFCET steps or diagram items keyed by `NodeId`.
    #[serde(default)]
    pub node_coords: BTreeMap<NodeId, [f64; 2]>,
}

/// Single MCU or PLC board instance inside a multi-board project (`[[boards]]`).
#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    pub id: String,
    pub profile: String,
    pub authoring_language: AuthoringLanguage,
    pub execution: ExecutionKind,
    pub scan_period_us: Option<u64>,
    pub layout: BoardLayout,
    pub program: BoardProgram,
    pub comments: Vec<Comment>,
    pub assumptions: Vec<Assumption>,
    pub presentation: BoardPresentation,
    pub span: Span,
}

/// Project-level ASL code authored without a board instance.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceProgram {
    pub authoring_language: AuthoringLanguage,
    pub program: BoardProgram,
    pub comments: Vec<Comment>,
    pub assumptions: Vec<Assumption>,
    pub presentation: BoardPresentation,
}

impl Default for SourceProgram {
    fn default() -> Self {
        Self {
            authoring_language: AuthoringLanguage::Asl,
            program: BoardProgram::default(),
            comments: Vec::new(),
            assumptions: Vec::new(),
            presentation: BoardPresentation::default(),
        }
    }
}

impl SourceProgram {
    /// Stable identity for diagnostics and source comment anchors.
    pub const DOCUMENT_ID: &'static str = "project_code";

    /// Adapts the program to the existing board-based document and language APIs.
    /// The adapter is never installed as a board instance in a project.
    #[must_use]
    pub fn to_document_board(&self) -> Board {
        Board {
            id: Self::DOCUMENT_ID.to_owned(),
            profile: "source-only".to_owned(),
            authoring_language: self.authoring_language,
            execution: if self.authoring_language == AuthoringLanguage::St {
                ExecutionKind::PlcScan
            } else {
                ExecutionKind::Cooperative
            },
            scan_period_us: None,
            layout: BoardLayout::default(),
            program: self.program.clone(),
            comments: self.comments.clone(),
            assumptions: self.assumptions.clone(),
            presentation: self.presentation.clone(),
            span: Span::default(),
        }
    }

    /// Extracts the fields belonging to the source document from its editing adapter.
    #[must_use]
    pub fn from_document_board(board: &Board) -> Self {
        Self {
            authoring_language: board.authoring_language,
            program: board.program.clone(),
            comments: board.comments.clone(),
            assumptions: board.assumptions.clone(),
            presentation: board.presentation.clone(),
        }
    }
}

/// External `.dendrilib` lock entry (`[[libraries]]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryLock {
    pub name: String,
    pub version: String,
    pub path: String,
    pub sha256: String,
}

/// External `pack.toml` lock entry (`[[packs]]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackLock {
    pub id: String,
    pub version: String,
    pub path: String,
    pub sha256: String,
}

/// External component placed on the simulation canvas (`[[components]]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentInstance {
    pub id: String,
    pub profile: String,
    pub label: String,
    pub layout: BoardLayout,
    pub params: BTreeMap<String, String>,
    pub span: Span,
}

/// Wire domain classification (`[[wires]]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireSignal {
    #[default]
    Digital,
    Analog,
    Power,
    Ground,
    AcPhase,
    Comm,
    Pneumatic,
    Hydraulic,
}

/// Physical wire connecting `<instance_id>.<port_id>` endpoints (`[[wires]]`).
#[derive(Debug, Clone, PartialEq)]
pub struct Wire {
    pub id: String,
    pub from: String,
    pub to: String,
    pub signal: WireSignal,
    pub waypoints: Vec<[f64; 2]>,
    pub span: Span,
}

/// Version of the canonical ASL semantics implemented by this reader.
pub const ASL_VERSION: &str = "0.0.1";

/// Top-level `[project]` header (`01` §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMeta {
    pub asl_version: String,
    pub requires: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
}

impl ProjectMeta {
    /// Reports an ASL revision this reader cannot interpret.
    #[must_use]
    pub fn incompatible_version(&self) -> Option<dendri_span::Diagnostic> {
        (self.asl_version != ASL_VERSION).then(|| {
            dendri_span::Diagnostic::new(
                dendri_span::ErrorCode::ErrUnsupportedVersion,
                format!(
                    "unsupported project asl_version `{}` (supported: `{ASL_VERSION}`)",
                    self.asl_version
                ),
            )
            .with_hint("Open this file with a reader that supports its declared ASL version.")
        })
    }
}

/// Complete single-file multi-board `dendriForge` v2 project.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub meta: ProjectMeta,
    pub libraries: Vec<LibraryLock>,
    pub packs: Vec<PackLock>,
    pub comments: Vec<Comment>,
    pub source: Option<Box<SourceProgram>>,
    pub hmi: Option<Box<crate::hmi::HmiDashboard>>,
    pub boards: Vec<Board>,
    pub components: Vec<ComponentInstance>,
    pub wires: Vec<Wire>,
}
