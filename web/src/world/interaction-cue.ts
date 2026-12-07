/** Whether two Interact cue word lists are the same (#1649): an unchanged cue is no call into a presenter. */
export function sameCue(a: readonly number[], b: readonly number[]): boolean {
  return a.length === b.length && a.every((word, index) => word === b[index]);
}
