// Runs async jobs one at a time, in the order they were asked for. Pure, so `node --test` can load it.

/** A queue of its own: each job starts only when the one before it has finished, or failed. */
export function serial() {
  let tail: Promise<unknown> = Promise.resolve();
  return <T>(job: () => Promise<T>): Promise<T> => {
    const done = tail.then(job);
    // A job that failed is its caller's business; the next one still runs.
    tail = done.catch(() => {});
    return done;
  };
}
