import { HUMAN_REVIEWER, REVIEW_OUTCOME_CHANGES, REVIEW_OUTCOME_PASS, REVIEW_STATE_PENDING } from '@/constants/review';
import type { ReviewOutcome, TaskRound } from '@/types/task';

/**
 * The outcome of a review round, decided by its reviewers: CHANGES when one asked for changes, PASS when all passed.
 * `review-human.md` is the request that opened the round, not a verdict on it: the reviewers only see the change once the
 * builder has reworked it for that request, so their PASS stands. Until they have all reported the request is what the round
 * says (CHANGES), except while the task is at work (`isWorking`) and a reviewer is still to report: then nothing is decided.
 */
function roundOutcome(round: TaskRound | undefined, isWorking = false): ReviewOutcome | null {
  const reviews = round?.reviews ?? {};

  const states = Object.values(reviews);

  const seats = Object.entries(reviews).filter(([name]) => name !== HUMAN_REVIEWER).map(([, state]) => state);

  if (seats.includes(REVIEW_OUTCOME_CHANGES)) {
    return REVIEW_OUTCOME_CHANGES;
  }

  if (seats.length > 0 && seats.every((state) => state === REVIEW_OUTCOME_PASS)) {
    return REVIEW_OUTCOME_PASS;
  }

  if (reviews[HUMAN_REVIEWER] === REVIEW_OUTCOME_CHANGES) {
    return isWorking && seats.includes(REVIEW_STATE_PENDING) ? null : REVIEW_OUTCOME_CHANGES;
  }

  return states.length > 0 && states.every((state) => state === REVIEW_OUTCOME_PASS) ? REVIEW_OUTCOME_PASS : null;
}

export default roundOutcome;
