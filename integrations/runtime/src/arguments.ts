/** Checks on what a caller passes, made before phux is started. */
import type { PlacementOptions, SpatialOptions } from "./adapter.js";

const SATELLITE_PANE_SELECTOR = /^[^/\s]+\/@\d+$/;

export function validatePlacement(options: PlacementOptions & { readonly satellite?: string }, allowSatellite: boolean): void {
  if (options.target === undefined && (options.split !== undefined || options.ratio !== undefined)) {
    throw new TypeError("target is required when split or ratio is provided");
  }
  if (options.target !== undefined) {
    if (options.target.trim().length === 0) throw new TypeError("target must be non-empty");
    if (SATELLITE_PANE_SELECTOR.test(options.target)) {
      throw new TypeError("explicit placement is local-only; satellite pane targets are unsupported");
    }
  }
  if (options.satellite !== undefined) {
    if (!allowSatellite) throw new TypeError("satellite is not supported for launch placement");
    if (options.target !== undefined) throw new TypeError("satellite and target placement cannot be combined");
  }
  if (options.split !== undefined && options.split !== "horizontal" && options.split !== "vertical") {
    throw new TypeError("split must be horizontal or vertical");
  }
  if (options.ratio !== undefined) requireRatio(options.ratio);
}

export function validateSpatial(first: string, second: string, options: SpatialOptions): void {
  validateDistinctTargets(first, second);
  if (options.direction !== undefined && options.direction !== "horizontal" && options.direction !== "vertical") {
    throw new TypeError("direction must be horizontal or vertical");
  }
  if (options.ratio !== undefined) requireRatio(options.ratio);
}

export function validateDistinctTargets(first: string, second: string): void {
  if (first.trim().length === 0 || second.trim().length === 0) {
    throw new TypeError("spatial targets must be non-empty");
  }
  if (first === second) throw new TypeError("spatial actions require two distinct targets");
  if (SATELLITE_PANE_SELECTOR.test(first) || SATELLITE_PANE_SELECTOR.test(second)) {
    throw new TypeError("spatial actions require local pane targets");
  }
}

export function pushSpatialGeometry(args: string[], options: SpatialOptions): void {
  if (options.direction !== undefined) args.push("--split", options.direction);
  if (options.ratio !== undefined) args.push("--ratio", String(options.ratio));
}

function requireRatio(value: number): void {
  if (!Number.isFinite(value) || value <= 0 || value >= 1) {
    throw new RangeError("ratio must be finite and strictly between 0 and 1");
  }
}

export function requireNonNegativeInteger(value: number, name: string): void {
  if (!Number.isSafeInteger(value) || value < 0) {
    throw new RangeError(`${name} must be a non-negative safe integer`);
  }
}

export function requirePositiveInteger(value: number, name: string): void {
  if (!Number.isSafeInteger(value) || value < 1) {
    throw new RangeError(`${name} must be a positive safe integer`);
  }
}
