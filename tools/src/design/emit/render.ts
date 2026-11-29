import { float, quote, type Model, type Scalar, type Ty } from "./model.ts";

export function typePrinter(scalar: Record<Scalar, string>, array: (element: string) => string) {
  function print(t: Ty): string {
    if (t.kind === "struct") return t.name;
    if (t.kind === "array") return array(print(t.of));
    return scalar[t.scalar];
  }
  return print;
}

export const scalarLiterals = { string: quote, bool: String, int: String, float, double: float };

interface LiteralSyntax {
  scalar: Record<Scalar, (value: any) => string>;
  array: { open: string; close: string; empty: string };
  struct: { open: string; close: string; field: (key: string) => string };
  trailingComma: boolean;
}

/** Print the same model walk with each target's delimiters, labels and scalar syntax. */
export function literalPrinter(model: Model, syntax: LiteralSyntax) {
  function block(open: string, close: string, lines: string[], depth: number): string {
    const comma = syntax.trailingComma && lines.length > 0 ? "," : "";
    return `${open}\n${lines.join(",\n")}${comma}\n${"    ".repeat(depth)}${close}`;
  }

  function print(t: Ty, value: any, depth: number): string {
    if (t.kind === "scalar") return syntax.scalar[t.scalar](value);
    const indent = "    ".repeat(depth + 1);
    if (t.kind === "array") {
      const { open, close, empty } = syntax.array;
      if (!value.length) return empty;
      if (t.of.kind === "scalar" && t.of.scalar !== "u64" && value.length <= 16) {
        return `${open}${value.map((item: any) => print(t.of, item, depth)).join(", ")}${close}`;
      }
      const lines = value.map((item: any) => `${indent}${print(t.of, item, depth + 1)}`);
      return block(open, close, lines, depth);
    }
    const { open, close, field } = syntax.struct;
    const struct = model.structs.find((candidate) => candidate.name === t.name)!;
    const lines = struct.fields.map(
      (f) => `${indent}${field(f.key)}${print(f.ty, value[f.key], depth + 1)}`,
    );
    return block(t.name + open, close, lines, depth);
  }
  return print;
}
