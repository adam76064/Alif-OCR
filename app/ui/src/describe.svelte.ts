// Asks the person what a picture shows, for people who cannot see it.

import type { Description } from "./book/schema.ts";

type Question = {
  /** Where the picture is. */
  picture: string;
  now: Description | null;
  /** How many more pictures are asked about after this one. */
  left?: number;
};
type Answer = { description: Description | null } | null;

export const asked = $state<{ now: (Question & { answer: (a: Answer) => void }) | null }>({ now: null });

/** Shows the question and waits. Without an answer nothing is to be changed. */
export const ask = (question: Question) =>
  new Promise<Answer>((done) => {
    asked.now?.answer(null);
    asked.now = {
      ...question,
      answer: (a) => {
        asked.now = null;
        done(a);
      },
    };
  });
