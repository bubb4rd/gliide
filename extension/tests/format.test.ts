import { describe, expect, it } from "vitest";
import {
  formatCharCount,
  formatCopyText,
  normalizeJobText,
} from "../lib/format";

describe("normalizeJobText", () => {
  it("normalizes line endings, NBSP, zero-width chars, and excessive whitespace", () => {
    const input =
      "  Senior\u00A0Engineer\u200B  \r\n\r\n\r\n  Build   reliable\t\tsystems.\r  ";
    expect(normalizeJobText(input)).toBe(
      "Senior Engineer\n\nBuild reliable systems.",
    );
  });

  it("normalizes bullet variants into clean hyphen bullets", () => {
    const input = [
      "Requirements:",
      "• 5+ years of Rust or TypeScript",
      "▪ Experience with SQLite",
      "◦ Strong communication",
      "* Remote friendly",
      "– Competitive salary",
    ].join("\n");

    expect(normalizeJobText(input)).toBe(
      [
        "Requirements:",
        "- 5+ years of Rust or TypeScript",
        "- Experience with SQLite",
        "- Strong communication",
        "- Remote friendly",
        "- Competitive salary",
      ].join("\n"),
    );
  });

  it("returns empty string for blank input", () => {
    expect(normalizeJobText("   \n\t\u200B  ")).toBe("");
  });
});

describe("formatCopyText", () => {
  it("keeps selections clean without prepending extra headers", () => {
    const result = formatCopyText({
      text: "• Own backend APIs\n• Mentor engineers",
      title: "Staff Engineer",
      company: "Acme Corp",
      isSelection: true,
    });
    expect(result).toBe("- Own backend APIs\n- Mentor engineers");
  });

  it("prepends title and company when missing from page body", () => {
    const result = formatCopyText({
      text: "About the role\n\nYou will build developer tools.",
      title: "Staff Engineer",
      company: "Acme Corp",
      isSelection: false,
    });
    expect(result).toBe(
      "Staff Engineer\nAcme Corp\n\nAbout the role\n\nYou will build developer tools.",
    );
  });

  it("does not duplicate title or company when already present near the top", () => {
    const result = formatCopyText({
      text: "Staff Engineer at Acme Corp\n\nBuild developer tools.",
      title: "Staff Engineer",
      company: "Acme Corp",
      isSelection: false,
    });
    expect(result).toBe("Staff Engineer at Acme Corp\n\nBuild developer tools.");
  });
});

describe("formatCharCount", () => {
  it("formats counts with separators", () => {
    expect(formatCharCount(0)).toBe("0 chars");
    expect(formatCharCount(4280)).toBe("4,280 chars");
  });
});
