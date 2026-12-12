import { describe, expect, it } from "vitest";
import { pastedImages } from "./paste";

const item = (kind: string, type: string) => ({ kind, type, getAsFile: () => new File(["x"], "f") });

describe("pastedImages", () => {
  it("picks image files and names their extension", () => {
    const r = pastedImages([item("file", "image/png"), item("file", "image/jpeg")]);
    expect(r.map((x) => x.ext)).toEqual(["png", "jpg"]);
  });
  it("ignores text and non-image files", () => {
    expect(pastedImages([item("string", "text/plain"), item("file", "application/pdf")])).toEqual([]);
  });
});
