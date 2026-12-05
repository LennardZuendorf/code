//! The finding model: severity, category, evidence and stable ids.
use serde_json::{Map, Value, json};

/// How severity is rated. It is given word for word to every agent that rates.
pub const RUBRIC: &str = "\
Rate severity by impact on this change, never by a skill's own buckets.\n\
must_fix: reachable through this change and harmful: data loss, a security hole, a broken core flow, an outage, or a stability risk a real request can hit; also a broken build or test, or an unmet requirement.\n\
should_fix: a wrong result that does not risk stability, or one reachable only through data nothing creates today; a new branch with no test; docs that contradict the code; a log weakness that hurts debugging.\n\
could_fix: style or convention only, with no effect on behaviour or debugging.\n\
A finding on code the change did not touch is pre_existing and never blocks.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    MustFix,
    ShouldFix,
    CouldFix,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MustFix => "must_fix",
            Self::ShouldFix => "should_fix",
            Self::CouldFix => "could_fix",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [Self::MustFix, Self::ShouldFix, Self::CouldFix]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Requirement,
    Correctness,
    Security,
    Data,
    Performance,
    Stability,
    Tests,
    Maintainability,
    Contract,
}

impl Category {
    const ALL: [Self; 9] = [
        Self::Requirement,
        Self::Correctness,
        Self::Security,
        Self::Data,
        Self::Performance,
        Self::Stability,
        Self::Tests,
        Self::Maintainability,
        Self::Contract,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Requirement => "requirement",
            Self::Correctness => "correctness",
            Self::Security => "security",
            Self::Data => "data",
            Self::Performance => "performance",
            Self::Stability => "stability",
            Self::Tests => "tests",
            Self::Maintainability => "maintainability",
            Self::Contract => "contract",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StageId {
    S1,
    S2,
    S3,
}

impl StageId {
    pub const ALL: [Self; 3] = [Self::S1, Self::S2, Self::S3];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::S1 => "S-1",
            Self::S2 => "S-2",
            Self::S3 => "S-3",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingVerdict {
    Confirmed,
    Rejected,
    Disputed,
    Pending,
}

impl FindingVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Rejected => "rejected",
            Self::Disputed => "disputed",
            Self::Pending => "pending",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::Confirmed,
            Self::Rejected,
            Self::Disputed,
            Self::Pending,
        ]
        .into_iter()
        .find(|v| v.as_str() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub file: String,
    pub line: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub id: String,
    pub stage: StageId,
    pub severity: Severity,
    pub category: Category,
    pub summary: String,
    pub evidence: Vec<Evidence>,
    pub verdict: FindingVerdict,
    pub pre_existing: bool,
    pub acknowledged: bool,
    pub check: Option<String>,
    pub fix_prompt: Option<String>,
}

/// Why an agent's finding did not become a [`Finding`].
#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    /// No file and line: the assertion is not reported as a finding.
    NoEvidence { summary: String },
    /// A shape error the engine can ask the agent to repair.
    Invalid(String),
}

pub(crate) fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn evidence_of(v: &Value) -> Option<Vec<Evidence>> {
    let items = v.get("evidence")?.as_array()?;
    if items.is_empty() {
        return None;
    }
    items
        .iter()
        .map(|e| {
            let file = e.get("file")?.as_str()?.trim();
            let line = e.get("line")?.as_u64().filter(|n| *n >= 1)?;
            (!file.is_empty()).then(|| Evidence {
                file: file.to_string(),
                line,
            })
        })
        .collect()
}

/// A stable id: the same defect keeps its id when its line moves or its
/// wording changes in whitespace or case.
pub fn assign_id(stage: StageId, category: Category, file: &str, summary: &str) -> String {
    let norm = summary
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let text = format!("{}|{}|{file}|{norm}", stage.as_str(), category.as_str());
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("f-{:012x}", hash >> 16)
}

fn optional_text(v: &Value, key: &str) -> Result<Option<String>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a non-empty string")),
    }
}

fn optional_flag(v: &Value, key: &str) -> Result<bool, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{key} must be a boolean")),
    }
}

/// Whether a reviewer marked a finding as a dismissed one raised again because
/// the code got worse. Only the stage decides whether the mark is honoured.
pub fn worse_flag(v: &Value) -> Result<bool, String> {
    optional_flag(v, "worse")
}

/// Parse one finding from a reviewer's answer. The reviewer never supplies the
/// verdict or the acknowledgement: both are decided by the verifier.
pub fn parse_finding(v: &Value, stage: StageId) -> Result<Finding, Rejection> {
    let summary = v
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let Some(evidence) = evidence_of(v) else {
        return Err(Rejection::NoEvidence { summary });
    };
    let invalid = |m: String| Rejection::Invalid(m);
    let severity_text = v
        .get("severity")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let severity = Severity::parse(severity_text).ok_or_else(|| {
        invalid(format!(
            "severity must be must_fix, should_fix or could_fix, got {severity_text:?}"
        ))
    })?;
    let category_text = v
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let category = Category::parse(category_text).ok_or_else(|| {
        invalid(format!(
            "category {category_text:?} is not a known category"
        ))
    })?;
    if summary.is_empty() {
        return Err(invalid("summary must be a non-empty string".into()));
    }
    let id = match v.get("id") {
        None | Some(Value::Null) => assign_id(stage, category, &evidence[0].file, &summary),
        Some(Value::String(s)) if id_ok(s) => s.clone(),
        Some(_) => return Err(invalid("id must use only letters, digits, . _ -".into())),
    };
    let pre_existing = optional_flag(v, "pre_existing").map_err(invalid)?;
    let fix_prompt = optional_text(v, "fix_prompt").map_err(invalid)?;
    Ok(Finding {
        id,
        stage,
        severity,
        category,
        summary,
        evidence,
        verdict: FindingVerdict::Pending,
        pre_existing,
        acknowledged: false,
        check: None,
        fix_prompt,
    })
}

impl Finding {
    /// Read a finding from a result file. Evidence is required here too.
    pub fn from_result(v: &Value) -> Result<Self, String> {
        let text = |key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("finding is missing {key}"))
        };
        let id = text("id")?;
        if !id_ok(id) {
            return Err(format!("finding id {id:?} is not valid"));
        }
        let stage = StageId::parse(text("stage")?).ok_or("finding stage is not S-1, S-2 or S-3")?;
        let severity =
            Severity::parse(text("severity")?).ok_or("finding severity is not a known tier")?;
        let category = Category::parse(text("category")?).ok_or("finding category is not known")?;
        let summary = text("summary")?.trim().to_string();
        if summary.is_empty() {
            return Err("finding summary is empty".into());
        }
        let evidence = evidence_of(v).ok_or("finding has no evidence")?;
        let verdict =
            FindingVerdict::parse(text("verdict")?).ok_or("finding verdict is not known")?;
        Ok(Self {
            id: id.to_string(),
            stage,
            severity,
            category,
            summary,
            evidence,
            verdict,
            pre_existing: optional_flag(v, "pre_existing")?,
            acknowledged: optional_flag(v, "acknowledged")?,
            check: optional_text(v, "check")?,
            fix_prompt: optional_text(v, "fix_prompt")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        m.insert("stage".into(), json!(self.stage.as_str()));
        m.insert("severity".into(), json!(self.severity.as_str()));
        m.insert("category".into(), json!(self.category.as_str()));
        m.insert("summary".into(), json!(self.summary));
        let evidence: Vec<Value> = self
            .evidence
            .iter()
            .map(|e| json!({ "file": e.file, "line": e.line }))
            .collect();
        m.insert("evidence".into(), Value::Array(evidence));
        m.insert("verdict".into(), json!(self.verdict.as_str()));
        m.insert("pre_existing".into(), json!(self.pre_existing));
        m.insert("acknowledged".into(), json!(self.acknowledged));
        if let Some(c) = &self.check {
            m.insert("check".into(), json!(c));
        }
        if let Some(f) = &self.fix_prompt {
            m.insert("fix_prompt".into(), json!(f));
        }
        Value::Object(m)
    }
}
