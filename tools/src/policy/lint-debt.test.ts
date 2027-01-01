import { expect, test } from "bun:test";
import { countDebt, debtChanges, debtIncreases, testSleeps } from "./lint-debt.ts";

test("counts Rust calls and lint allowances across comments and whitespace", () => {
  const source = String.raw`
    #![allow(clippy::unwrap_used)]
    #[cfg_attr(test, allow(clippy::expect_used))]
    #[cfg_attr(all(test, unix), allow(dead_code), allow(unused))]
    fn run() {
      // let _ = x.unwrap();
      /* outer /* nested */ x.expect(""); #[allow(dead_code)] */
      let _ = "escaped quote: \" then .unwrap()";
      let _ = cr##"raw quote: " then .unwrap() #[allow(dead_code)]"##;
      let _ = br#".unwrap()"#;
      let _ = '"';
      let _ = x. /* gap */ r#unwrap
        ();
      let _ = x.expect("message");
      let _ = values.map(Option :: unwrap);
      let _ = Result::expect(x, "message");
      let _ = x.unwrap_or_default();
    }
  `;
  expect(countDebt(source)).toEqual({ allow: 4, unwrap: 2, expect: 2, sleep: 0 });
});

test("counts the sleeps of tests, and not those the product needs", () => {
  const shipped = "fn poll() { sleep(POLL); }";
  expect(
    testSleeps({
      "crates/a/src/lib.rs": `${shipped} #[cfg(test)] mod tests { fn t() { thread::sleep(A); } }`,
      "crates/a/src/b.rs": `${shipped} #[cfg(test)] mod tests;`,
      "crates/a/src/b/tests.rs": "async fn t() { sleep(B).await; } // sleep(C)",
      "crates/a/tests/it.rs": "fn t() { std::thread::sleep(D); let sleep = no_sleep(E); }",
    }),
  ).toBe(3);
});

test("compares every metric within its own crate and requires lower budgets to be recorded", () => {
  const old = {
    a: { allow: 2, unwrap: 4, expect: 0, sleep: 0 },
    b: { allow: 0, unwrap: 1, expect: 0, sleep: 0 },
  };
  const next = {
    a: { allow: 3, unwrap: 2, expect: 0, sleep: 0 },
    c: { allow: 0, unwrap: 0, expect: 1, sleep: 0 },
  };
  expect(debtChanges(old, next, false)).toEqual([
    "a allow: 2 → 3",
    "a unwrap: 4 → 2",
    "b unwrap: 1 → 0",
    "c expect: 0 → 1",
  ]);
  expect(debtChanges(old, next, true)).toEqual(["a allow: 2 → 3", "c expect: 0 → 1"]);
});

test("lets a new crate bring along only what the others lost", () => {
  const row = (unwrap: number) => ({ allow: 0, unwrap, expect: 0, sleep: 0 });
  expect(debtIncreases({ a: row(5) }, { a: row(2), b: row(3) })).toEqual([]);
  expect(debtIncreases({ a: row(5) }, { a: row(2), b: row(4) })).toEqual(["b unwrap: 0 → 4"]);
  expect(debtIncreases({ a: row(5) }, { a: row(5), b: row(1) })).toEqual(["b unwrap: 0 → 1"]);
  // One that was there takes nothing over, and two new ones share what was lost.
  expect(debtIncreases({ a: row(5), c: row(0) }, { a: row(2), c: row(3) })).toEqual([
    "c unwrap: 0 → 3",
  ]);
  expect(debtIncreases({ a: row(5) }, { a: row(2), b: row(2), d: row(2) })).toEqual([
    "b unwrap: 0 → 2",
    "d unwrap: 0 → 2",
  ]);
});
