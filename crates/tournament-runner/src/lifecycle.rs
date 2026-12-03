//! Model of the frozen TournamentRegistry guards (oracle for the coordinator; contracts/src is read-only).
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum State {
    Created,
    RegistrationOpen,
    SubmissionsClosed,
    Frozen,
    Seeded,
    Qualification,
    QualificationCommitted,
    Final,
    ResultsCommitted,
    Finalized,
    Cancelled,
}

const STATE_NAMES: [(&str, State); 11] = [
    ("CREATED", State::Created),
    ("REGISTRATION_OPEN", State::RegistrationOpen),
    ("SUBMISSIONS_CLOSED", State::SubmissionsClosed),
    ("FROZEN", State::Frozen),
    ("SEEDED", State::Seeded),
    ("QUALIFICATION", State::Qualification),
    ("QUALIFICATION_COMMITTED", State::QualificationCommitted),
    ("FINAL", State::Final),
    ("RESULTS_COMMITTED", State::ResultsCommitted),
    ("FINALIZED", State::Finalized),
    ("CANCELLED", State::Cancelled),
];

impl State {
    pub fn from_name(name: &str) -> Option<State> {
        STATE_NAMES.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
    }

    pub fn name(self) -> &'static str {
        STATE_NAMES.iter().find(|(_, s)| *s == self).map(|(n, _)| *n).expect("every state is named")
    }

    /// Ordinal of the frozen `ITournamentRegistry.State` enum.
    pub fn from_ordinal(ordinal: u64) -> Option<State> {
        STATE_NAMES.get(usize::try_from(ordinal).ok()?).map(|(_, s)| *s)
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Admin,
    Publisher,
    Anyone,
}

impl Role {
    pub fn from_name(name: &str) -> Option<Role> {
        match name {
            "ADMIN" => Some(Role::Admin),
            "PUBLISHER" => Some(Role::Publisher),
            "ANYONE" => Some(Role::Anyone),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    OrganizerAbortPreFreeze,
    MinParticipantsNotMet,
    SeedWindowMissed,
    StageTimeout,
    ArtifactUnavailable,
    InfraRetryExhausted,
    RulesetDefect,
    ResultInvalidated,
}

impl Reason {
    pub fn from_name(name: &str) -> Option<Reason> {
        Some(match name {
            "ORGANIZER_ABORT_PRE_FREEZE" => Reason::OrganizerAbortPreFreeze,
            "MIN_PARTICIPANTS_NOT_MET" => Reason::MinParticipantsNotMet,
            "SEED_WINDOW_MISSED" => Reason::SeedWindowMissed,
            "STAGE_TIMEOUT" => Reason::StageTimeout,
            "ARTIFACT_UNAVAILABLE" => Reason::ArtifactUnavailable,
            "INFRA_RETRY_EXHAUSTED" => Reason::InfraRetryExhausted,
            "RULESET_DEFECT" => Reason::RulesetDefect,
            "RESULT_INVALIDATED" => Reason::ResultInvalidated,
            _ => return None,
        })
    }

    /// Ordinal of the frozen `ITournamentRegistry.CancellationReason` enum.
    pub fn ordinal(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Call {
    OpenRegistration,
    CloseSubmissions,
    Freeze,
    FinalizeSeed,
    StartQualification,
    CommitQualification,
    StartFinal,
    CommitResults,
    Finalize,
    Cancel { reason: Reason, evidence_present: bool },
    RecordInvalidity { evidence_present: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Facts {
    pub state: State,
    pub caller: Role,
    pub block: u64,
    pub timestamp: u64,
    pub submission_deadline: u64,
    pub target_block: u64,
    pub confirm_depth: u64,
    pub qualification_block: u64,
    pub stage_deadline: u64,
    pub result_committed_at: u64,
    pub challenge_window: u64,
    pub approved_participants: u32,
    pub min_participants: u32,
    pub ranked: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Moves(State),
    EventOnly,
}

/// Solidity error names (the frozen diagnostic selectors).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    AdminRequired,
    PublisherRequired,
    InvalidState,
    InsufficientApprovedParticipants,
    SubmissionDeadlineNotReached,
    SeedTargetNotPassed,
    SeedWindowExpired,
    InsufficientConfirmations,
    ChallengeWindowOpen,
    ChallengeWindowExpired,
    StageDeadlineNotPassed,
    SeedWindowStillOpen,
    InvalidCancellationReason,
    CancellationEvidenceRequired,
    CancellationAfterResultsCommit,
    InvalidityEvidenceRequired,
}

impl Refusal {
    pub fn name(self) -> &'static str {
        match self {
            Refusal::AdminRequired => "AdminRequired",
            Refusal::PublisherRequired => "PublisherRequired",
            Refusal::InvalidState => "InvalidState",
            Refusal::InsufficientApprovedParticipants => "InsufficientApprovedParticipants",
            Refusal::SubmissionDeadlineNotReached => "SubmissionDeadlineNotReached",
            Refusal::SeedTargetNotPassed => "SeedTargetNotPassed",
            Refusal::SeedWindowExpired => "SeedWindowExpired",
            Refusal::InsufficientConfirmations => "InsufficientConfirmations",
            Refusal::ChallengeWindowOpen => "ChallengeWindowOpen",
            Refusal::ChallengeWindowExpired => "ChallengeWindowExpired",
            Refusal::StageDeadlineNotPassed => "StageDeadlineNotPassed",
            Refusal::SeedWindowStillOpen => "SeedWindowStillOpen",
            Refusal::InvalidCancellationReason => "InvalidCancellationReason",
            Refusal::CancellationEvidenceRequired => "CancellationEvidenceRequired",
            Refusal::CancellationAfterResultsCommit => "CancellationAfterResultsCommit",
            Refusal::InvalidityEvidenceRequired => "InvalidityEvidenceRequired",
        }
    }
}

pub const SEED_WINDOW: u64 = 256;

fn require(facts: &Facts, role: Role) -> Result<(), Refusal> {
    match (role, facts.caller) {
        (Role::Admin, Role::Admin) | (Role::Publisher, Role::Publisher) | (Role::Anyone, _) => Ok(()),
        (Role::Admin, _) => Err(Refusal::AdminRequired),
        _ => Err(Refusal::PublisherRequired),
    }
}

fn in_state(facts: &Facts, state: State) -> Result<(), Refusal> {
    if facts.state == state { Ok(()) } else { Err(Refusal::InvalidState) }
}

fn moves(next: State) -> Result<Outcome, Refusal> {
    Ok(Outcome::Moves(next))
}

fn challenge_open(facts: &Facts) -> bool {
    facts.timestamp < facts.result_committed_at.saturating_add(facts.challenge_window)
}

/// Mirrors the guard order of `TournamentRegistry.sol` (modifier, then state, then timing).
pub fn check(call: Call, facts: &Facts) -> Result<Outcome, Refusal> {
    match call {
        Call::OpenRegistration => {
            require(facts, Role::Admin)?;
            in_state(facts, State::Created)?;
            moves(State::RegistrationOpen)
        }
        Call::CloseSubmissions => {
            in_state(facts, State::RegistrationOpen)?;
            if facts.timestamp < facts.submission_deadline {
                return Err(Refusal::SubmissionDeadlineNotReached);
            }
            moves(State::SubmissionsClosed)
        }
        Call::Freeze => {
            require(facts, Role::Admin)?;
            in_state(facts, State::SubmissionsClosed)?;
            if facts.approved_participants < facts.min_participants {
                return Err(Refusal::InsufficientApprovedParticipants);
            }
            moves(State::Frozen)
        }
        Call::FinalizeSeed => {
            in_state(facts, State::Frozen)?;
            if facts.block <= facts.target_block {
                return Err(Refusal::SeedTargetNotPassed);
            }
            if facts.block > facts.target_block + SEED_WINDOW {
                return Err(Refusal::SeedWindowExpired);
            }
            moves(State::Seeded)
        }
        Call::StartQualification => {
            require(facts, Role::Admin)?;
            in_state(facts, State::Seeded)?;
            moves(State::Qualification)
        }
        Call::CommitQualification => {
            require(facts, Role::Publisher)?;
            in_state(facts, State::Qualification)?;
            moves(State::QualificationCommitted)
        }
        Call::StartFinal => {
            require(facts, Role::Publisher)?;
            in_state(facts, State::QualificationCommitted)?;
            if facts.block < facts.qualification_block + facts.confirm_depth {
                return Err(Refusal::InsufficientConfirmations);
            }
            moves(State::Final)
        }
        Call::CommitResults => {
            require(facts, Role::Publisher)?;
            in_state(facts, State::Final)?;
            moves(State::ResultsCommitted)
        }
        Call::Finalize => {
            in_state(facts, State::ResultsCommitted)?;
            if challenge_open(facts) {
                return Err(Refusal::ChallengeWindowOpen);
            }
            moves(State::Finalized)
        }
        Call::Cancel { reason, evidence_present } => cancel(reason, evidence_present, facts),
        Call::RecordInvalidity { evidence_present } => {
            require(facts, Role::Admin)?;
            if !matches!(facts.state, State::ResultsCommitted | State::Finalized) {
                return Err(Refusal::InvalidState);
            }
            if !evidence_present {
                return Err(Refusal::InvalidityEvidenceRequired);
            }
            if facts.state == State::Finalized {
                return Ok(Outcome::EventOnly);
            }
            if !challenge_open(facts) {
                return Err(Refusal::ChallengeWindowExpired);
            }
            moves(State::Cancelled)
        }
    }
}

fn cancel(reason: Reason, evidence_present: bool, facts: &Facts) -> Result<Outcome, Refusal> {
    if matches!(facts.state, State::ResultsCommitted | State::Finalized) {
        return Err(Refusal::CancellationAfterResultsCommit);
    }
    if facts.state == State::Cancelled {
        return Err(Refusal::InvalidState);
    }
    match reason {
        Reason::OrganizerAbortPreFreeze | Reason::MinParticipantsNotMet => {
            require(facts, Role::Admin)?;
            if facts.state >= State::Frozen {
                return Err(Refusal::InvalidCancellationReason);
            }
            if reason == Reason::MinParticipantsNotMet && (!facts.ranked || facts.approved_participants >= 3) {
                return Err(Refusal::InvalidCancellationReason);
            }
        }
        Reason::SeedWindowMissed => {
            if facts.state != State::Frozen {
                return Err(Refusal::InvalidCancellationReason);
            }
            if facts.block <= facts.target_block + SEED_WINDOW {
                return Err(Refusal::SeedWindowStillOpen);
            }
        }
        Reason::StageTimeout => {
            if !matches!(facts.state, State::Qualification | State::Final) {
                return Err(Refusal::InvalidCancellationReason);
            }
            if facts.timestamp <= facts.stage_deadline {
                return Err(Refusal::StageDeadlineNotPassed);
            }
        }
        Reason::ArtifactUnavailable | Reason::InfraRetryExhausted | Reason::RulesetDefect => {
            require(facts, Role::Admin)?;
            if facts.state < State::Frozen {
                return Err(Refusal::InvalidCancellationReason);
            }
            if !evidence_present {
                return Err(Refusal::CancellationEvidenceRequired);
            }
        }
        Reason::ResultInvalidated => return Err(Refusal::InvalidCancellationReason),
    }
    moves(State::Cancelled)
}
