//! The abstract content of a task folder and the stage that the stage table derives from it
//! (PRD-03 section 10.7, PRD-14 section 10.4.1). It is written from the table and shares no code with
//! the product, so that the two can be compared.

/// The most review rounds a state holds: the exploration bound of 7, and the one step past it.
const ROUND_CAPACITY: usize = 8;
/// Every answered entry costs a human step and at most one entry is open, so this many entries serve a
/// budget of `MAXIMUM_HUMAN_STEPS`.
const ENTRY_CAPACITY: usize = 4;
pub const MAXIMUM_HUMAN_STEPS: u8 = 3;
/// Returns of one gate that need no human (KP-112).
pub const RETURNS_WITHOUT_HUMAN: u8 = 2;

/// The rules that the mutants of PRD-14 section 10.4.4 change. `Rules::TABLE` is the stage table.
#[derive(Clone, Copy)]
pub struct Rules {
    /// Round 1 still needs rework once its spec check has started, and an empty round folder is ignored.
    pub spec_copy_keeps_round_one_in_rework: bool,
    pub revise_needs_target_document: bool,
    pub revise_moves_handover: bool,
    pub returns_used_up_condition: bool,
}

impl Rules {
    pub const TABLE: Self = Self {
        spec_copy_keeps_round_one_in_rework: true,
        revise_needs_target_document: true,
        revise_moves_handover: true,
        returns_used_up_condition: true,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Gate {
    Intent,
    Spec,
}

pub const GATES: [Gate; 2] = [Gate::Intent, Gate::Spec];

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Document {
    #[default]
    Missing,
    Draft,
    Approved,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum RoundKind {
    #[default]
    Automatic,
    Human,
    Drift,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RoundResult {
    Clean,
    Changes,
    FailedCriterion,
    WaitsForHumanAction,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub struct Round {
    pub kind: RoundKind,
    pub result: Option<RoundResult>,
    pub spec_check_passed: bool,
    pub spec_copy_exists: bool,
    /// `acceptance.md` no longer passes because the spec check changed a verification method.
    pub acceptance_outdated: bool,
}

impl Round {
    pub fn new(kind: RoundKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// The result that stage derivation sees: an outdated round is not complete.
    pub fn complete_result(self) -> Option<RoundResult> {
        self.result.filter(|_| !self.acceptance_outdated)
    }

    pub fn is_bad(self) -> bool {
        matches!(
            self.complete_result(),
            Some(RoundResult::Changes | RoundResult::FailedCriterion)
        )
    }
}

/// The condition of PRD-03 section 10.7.1 that an entry of `needs-human.md` records.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Condition {
    #[default]
    IntentQuestion,
    SpecQuestion,
    BuildQuestion,
    DecisionQuestion,
    BadRound,
    SecondDrift,
    HumanAction,
    UncertainHandover,
    ReturnsUsedUp(Gate),
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub struct Entry {
    pub condition: Condition,
    /// The review round, or the number of the return for `ReturnsUsedUp`; 0 where neither applies.
    pub number: u8,
    pub open: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Verdict {
    Approve,
    Escalate,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Handover {
    #[default]
    Missing,
    /// `handover.md` without `Completed:`, written for the decision of this round.
    Partial(u8),
    Completed,
    /// Only with `Rules::revise_moves_handover` off: left over from the revision that reached this round.
    FromEarlierRevision(u8),
}

/// One state of the exploration. Two states are the same when every field is equal, the remaining
/// human steps included.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub struct State {
    /// The task has at least one `human-action` acceptance criterion.
    pub has_human_action_criterion: bool,
    pub intent: Document,
    pub intent_has_question: bool,
    pub spec: Document,
    pub spec_has_question: bool,
    /// Per gate, the largest passing return and the `Return:` line of the upstream document.
    returns: [u8; 2],
    return_lines: [u8; 2],
    pub build_ready: bool,
    pub build_has_question: bool,
    /// Bit `n` set: `build.md` has `## Rework after round n`.
    pub rework_marks: u16,
    rounds: [Round; ROUND_CAPACITY],
    round_count: u8,
    /// A round folder without files after the last round.
    pub empty_round_folder: bool,
    pub decision: Option<(Verdict, u8)>,
    entries: [Entry; ENTRY_CAPACITY],
    entry_count: u8,
    pub handover: Handover,
    pub cancelled: bool,
    /// Findings that a finished rework has handled, for P-10; not a file of the task.
    pub handled: Findings,
    pub human_steps_left: u8,
}

/// Findings per kind, bit `n` for round `n`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub struct Findings {
    pub changes: u16,
    pub failures: u16,
    pub notes: u16,
}

impl Findings {
    pub fn union(self, other: Self) -> Self {
        Self {
            changes: self.changes | other.changes,
            failures: self.failures | other.failures,
            notes: self.notes | other.notes,
        }
    }

    pub fn without(self, other: Self) -> Self {
        Self {
            changes: self.changes & !other.changes,
            failures: self.failures & !other.failures,
            notes: self.notes & !other.notes,
        }
    }

    /// Only the findings of rounds before `round`.
    pub fn before(self, round: usize) -> Self {
        let mask = bit(round) - 1;
        Self {
            changes: self.changes & mask,
            failures: self.failures & mask,
            notes: self.notes & mask,
        }
    }
}

pub fn bit(round: usize) -> u16 {
    1 << round
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Error,
    Cancelled,
    Done,
    NeedsHuman,
    NeedsIntake,
    NeedsIntentFix,
    NeedsIntentApproval,
    NeedsSpecCheck,
    NeedsSpec,
    NeedsSpecFix,
    NeedsSpecApproval,
    NeedsBuild,
    NeedsRework,
    NeedsReview,
    NeedsDecision,
    NeedsHandover,
}

impl State {
    /// A new task without documents.
    pub fn new(human_steps: u8, has_human_action_criterion: bool) -> Self {
        Self {
            has_human_action_criterion,
            human_steps_left: human_steps,
            ..Self::default()
        }
    }

    /// The rounds that hold at least one file; round `n` is at index `n - 1`.
    pub fn rounds(&self) -> &[Round] {
        &self.rounds[..usize::from(self.round_count)]
    }

    /// `<R>` of the stage table.
    pub fn latest_round_number(&self) -> usize {
        usize::from(self.round_count)
    }

    fn latest_round(&self) -> Option<Round> {
        self.rounds().last().copied()
    }

    /// Every change of the round list also drops the empty round folder.
    pub fn open_round(&mut self, kind: RoundKind) {
        self.rounds[self.latest_round_number()] = Round::new(kind);
        self.round_count += 1;
        self.empty_round_folder = false;
    }

    pub fn change_latest_round(&mut self, change: impl FnOnce(&mut Round)) {
        let latest = self.latest_round_number() - 1;
        change(&mut self.rounds[latest]);
        self.empty_round_folder = false;
    }

    pub fn keep_rounds(&mut self, count: usize) {
        self.rounds[count..].fill(Round::default());
        self.round_count = self.round_count.min(count as u8);
        self.empty_round_folder = false;
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries[..usize::from(self.entry_count)]
    }

    pub fn open_entry(&self) -> Option<Entry> {
        self.entries().iter().copied().find(|entry| entry.open)
    }

    pub fn add_entry(&mut self, condition: Condition, number: u8) {
        self.entries[usize::from(self.entry_count)] = Entry {
            condition,
            number,
            open: true,
        };
        self.entry_count += 1;
    }

    pub fn close_entries(&mut self) {
        self.entries.iter_mut().for_each(|entry| entry.open = false);
    }

    pub fn remove_entries(&mut self) {
        self.entries = Default::default();
        self.entry_count = 0;
    }

    pub fn has_entry(&self, condition: Condition, number: u8) -> bool {
        self.entries()
            .iter()
            .any(|entry| entry.condition == condition && entry.number == number)
    }

    pub fn has_answered(&self, condition: Condition, number: u8) -> bool {
        self.entries()
            .iter()
            .any(|entry| entry.condition == condition && entry.number == number && !entry.open)
    }

    pub fn returns(&self, gate: Gate) -> u8 {
        self.returns[gate as usize]
    }

    pub fn return_line(&self, gate: Gate) -> u8 {
        self.return_lines[gate as usize]
    }

    pub fn add_return(&mut self, gate: Gate) {
        self.returns[gate as usize] += 1;
    }

    /// The upstream agent writes `Return:` with the largest return number.
    pub fn write_return_line(&mut self, gate: Gate) {
        self.return_lines[gate as usize] = self.returns[gate as usize];
    }

    pub fn drop_return_line(&mut self, gate: Gate) {
        self.return_lines[gate as usize] = 0;
    }

    pub fn remove_returns(&mut self, gate: Gate) {
        self.returns[gate as usize] = 0;
        self.return_lines[gate as usize] = 0;
    }

    /// A return is open only while the downstream document is absent.
    pub fn return_is_open(&self, gate: Gate) -> bool {
        self.returns(gate) > self.return_line(gate)
            && match gate {
                Gate::Intent => self.spec == Document::Missing,
                Gate::Spec => self.round_count == 0 && !self.build_ready,
            }
    }

    fn return_is_allowed(&self, gate: Gate) -> bool {
        let number = self.returns(gate);
        self.return_is_open(gate)
            && (number <= RETURNS_WITHOUT_HUMAN
                || self.has_answered(Condition::ReturnsUsedUp(gate), number))
    }

    pub fn current_verdict(&self) -> Option<Verdict> {
        self.decision
            .filter(|(_, round)| usize::from(*round) == self.latest_round_number())
            .map(|(verdict, _)| verdict)
    }

    /// "Round `<R>` needs rework".
    pub fn needs_rework(&self, rules: Rules) -> bool {
        self.latest_round().is_some_and(|latest| {
            latest.kind == RoundKind::Human
                || self.round_count == 1
                    && (latest.is_bad()
                        || rules.spec_copy_keeps_round_one_in_rework && latest.spec_copy_exists)
        })
    }

    pub fn spec_check_is_running(&self, rules: Rules) -> bool {
        self.needs_rework(rules)
            && self
                .latest_round()
                .is_some_and(|latest| !latest.spec_check_passed)
    }

    pub fn build_is_ready(&self) -> bool {
        self.build_ready && !self.build_has_question
    }

    pub fn rework_is_done(&self) -> bool {
        self.latest_round().is_some_and(|latest| {
            latest.spec_check_passed
                && self.build_is_ready()
                && self.rework_marks & bit(self.latest_round_number()) != 0
        })
    }

    fn rounds_are_valid(&self, rules: Rules) -> bool {
        if !rules.spec_copy_keeps_round_one_in_rework && self.empty_round_folder {
            return false;
        }
        self.rounds().iter().enumerate().all(|(index, round)| {
            index == 0
                || round.kind != RoundKind::Automatic
                || index == 1 && self.rounds[0].spec_check_passed
        })
    }

    /// The first condition N-1 to N-4 or N-6 that holds without an entry.
    pub fn unrecorded_condition(&self, rules: Rules) -> Option<(Condition, u8)> {
        let number = self.round_count;
        let missing = |condition, number| !self.has_entry(condition, number);
        if self.intent == Document::Draft
            && self.intent_has_question
            && missing(Condition::IntentQuestion, 0)
        {
            return Some((Condition::IntentQuestion, 0));
        }
        if self.spec == Document::Draft
            && self.spec_has_question
            && !self.spec_check_is_running(rules)
            && missing(Condition::SpecQuestion, 0)
        {
            return Some((Condition::SpecQuestion, 0));
        }
        if self.build_has_question && missing(Condition::BuildQuestion, number) {
            return Some((Condition::BuildQuestion, number));
        }
        if self.current_verdict() == Some(Verdict::Escalate)
            && missing(Condition::DecisionQuestion, number)
        {
            return Some((Condition::DecisionQuestion, number));
        }
        if let Some(latest) = self.latest_round() {
            if number > 1 && latest.is_bad() && missing(Condition::BadRound, number) {
                return Some((Condition::BadRound, number));
            }
            if number > 1
                && latest.kind == RoundKind::Drift
                && self.rounds[usize::from(number) - 2].kind == RoundKind::Drift
                && missing(Condition::SecondDrift, number)
            {
                return Some((Condition::SecondDrift, number));
            }
            if latest.complete_result() == Some(RoundResult::WaitsForHumanAction)
                && missing(Condition::HumanAction, number)
            {
                return Some((Condition::HumanAction, number));
            }
        }
        GATES.into_iter().find_map(|gate| {
            let condition = Condition::ReturnsUsedUp(gate);
            let returned = self.returns(gate);
            (rules.returns_used_up_condition
                && self.return_is_open(gate)
                && returned > RETURNS_WITHOUT_HUMAN
                && missing(condition, returned))
            .then_some((condition, returned))
        })
    }

    /// The findings that exist in round files.
    pub fn findings(&self) -> Findings {
        let mut found = Findings::default();
        for (index, round) in self.rounds().iter().enumerate() {
            let number = bit(index + 1);
            match round.result {
                Some(RoundResult::Changes) => found.changes |= number,
                Some(RoundResult::FailedCriterion) => found.failures |= number,
                _ => {}
            }
            if round.kind == RoundKind::Human {
                found.notes |= number;
            }
        }
        found
    }

    /// "Findings not yet handled for the spec check of round `<R>`" (PRD-03 section 10.7).
    pub fn unhandled_findings(&self) -> Findings {
        let latest = self.latest_round_number();
        let mut unhandled = self.findings().before(latest);
        for (index, earlier) in self.rounds().iter().enumerate() {
            let rework = index + 1;
            if rework >= latest
                || !earlier.spec_check_passed
                || self.rework_marks & bit(rework) == 0
            {
                continue;
            }
            // Rework `rework` handles the items of the rounds up to its own number, except the review
            // findings of a human round, which is reviewed after its own rework.
            let up_to = bit(rework + 1) - 1;
            let human = (0..rework)
                .filter(|round| self.rounds[*round].kind == RoundKind::Human)
                .fold(0, |mask, round| mask | bit(round + 1));
            let reviewed = up_to & !(human & bit(rework));
            unhandled = unhandled.without(Findings {
                changes: reviewed,
                failures: reviewed,
                notes: up_to,
            });
        }
        unhandled
    }

    pub fn stage(&self, rules: Rules) -> Stage {
        if self.cancelled {
            return Stage::Cancelled;
        }
        if !self.rounds_are_valid(rules) {
            return Stage::Error;
        }
        let verdict = self.current_verdict();
        if verdict == Some(Verdict::Approve) && self.handover == Handover::Completed {
            return Stage::Done;
        }
        if self.open_entry().is_some() || self.unrecorded_condition(rules).is_some() {
            return Stage::NeedsHuman;
        }
        if self.intent == Document::Missing
            || self.intent == Document::Draft
                && self.intent_has_question
                && self.has_answered(Condition::IntentQuestion, 0)
        {
            return Stage::NeedsIntake;
        }
        if self.return_is_allowed(Gate::Intent) {
            return Stage::NeedsIntentFix;
        }
        if self.intent == Document::Draft {
            return Stage::NeedsIntentApproval;
        }
        if self.spec_check_is_running(rules) {
            return Stage::NeedsSpecCheck;
        }
        if self.spec == Document::Missing
            || self.spec == Document::Draft
                && self.spec_has_question
                && self.has_answered(Condition::SpecQuestion, 0)
        {
            return Stage::NeedsSpec;
        }
        if self.return_is_allowed(Gate::Spec) {
            return Stage::NeedsSpecFix;
        }
        if self.spec == Document::Draft {
            return Stage::NeedsSpecApproval;
        }
        let Some(latest) = self.latest_round() else {
            return if self.build_is_ready() {
                Stage::NeedsReview
            } else {
                Stage::NeedsBuild
            };
        };
        if self.needs_rework(rules) && !self.rework_is_done() {
            return Stage::NeedsRework;
        }
        if self.round_count == 1 && self.needs_rework(rules) {
            return Stage::NeedsReview;
        }
        let answered_escalation = verdict == Some(Verdict::Escalate)
            && self.has_answered(Condition::DecisionQuestion, self.round_count);
        match latest.complete_result() {
            None => Stage::NeedsReview,
            Some(RoundResult::Clean) if verdict.is_none() => Stage::NeedsDecision,
            Some(_) if answered_escalation => Stage::NeedsDecision,
            Some(_) if verdict == Some(Verdict::Approve) => Stage::NeedsHandover,
            Some(_) => Stage::Error,
        }
    }
}
