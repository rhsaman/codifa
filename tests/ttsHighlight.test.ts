// Unit tests for the live spoken-sentence highlight core (src/lib/ttsHighlight.ts).
//
// Only the pure matching rule is checked here: the DOM half (TreeWalker, Range,
// CSS.highlights) stays out of these tests on purpose, the same convention as
// chatFind.test.ts. The rule is what carries the regression risk — markdown
// markers and spacing differ between the stored text and the rendered bubble,
// so a chunk is located by its WORD TOKENS, not by raw substring.
import { locateSpan, locateSpans, tokenize } from "../src/lib/ttsHighlight";

export {};

let failed = 0;
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ok ${name}`);
  } else {
    failed++;
    console.error(`  FAIL ${name}`, extra ?? "");
  }
}

console.log("1) tokenizing — offsets map back onto the source string:");
{
  const src = "سلام دنیا، این یک تست است";
  const toks = tokenize(src);
  check("persian words become tokens", toks.length === 6, toks.map((t) => t.text));
  check(
    "every token slice equals its own text",
    toks.every((t) => src.slice(t.start, t.end) === t.text),
    toks,
  );
  check("punctuation is not a token", !toks.some((t) => t.text.includes("،")));
}

console.log("2) locating a sentence that markdown markers decorated:");
{
  // The stored text carries `**` and a link target; the rendered run does not.
  const rendered = tokenize("این جمله پررنگ است و ادامه دارد");
  const spoken = tokenize("این جمله **پررنگ** است و ادامه دارد.");
  const span = locateSpan(rendered, spoken);
  check("a decorated sentence still resolves", span !== null, span);
  check(
    "the span covers the sentence from its first word",
    span !== null && rendered.some((t) => t.start === span.start),
    span,
  );
}

console.log("3) a repeated sentence picks the FIRST occurrence in the bubble:");
{
  const rendered = tokenize("تکرار تکرار تکرار پایان");
  const span = locateSpan(rendered, tokenize("تکرار"));
  check("the earliest hit wins", span !== null && span.start === 0, span);
}

console.log("4) no false positive when the words are absent:");
{
  const rendered = tokenize("این پیام چیز دیگری می‌گوید");
  check("an unrelated sentence does not match", locateSpan(rendered, tokenize("جمله‌ای که نیست")) === null);
  check("empty wanted text does not match", locateSpan(rendered, tokenize("")) === null);
  check("empty rendered run does not match", locateSpan(tokenize(""), tokenize("سلام")) === null);
}

console.log("5) a hard-split chunk is anchored by its head, not its tail:");
{
  // The chunker may cut a long sentence, so the stored chunk can carry words the
  // rendered run never received. The first tokens are the stable anchor.
  const rendered = tokenize("این یک جمله بسیار طولانی است");
  const cut = tokenize("این یک جمله بسیار طولانی است که ادامه‌اش در حباب نیست");
  check("a chunk longer than the run still resolves", locateSpan(rendered, cut) !== null);
}

console.log("6) a single-word chunk resolves:");
{
  const rendered = tokenize("بله");
  const span = locateSpan(rendered, tokenize("بله"));
  check("one-word chunk matches", span !== null && span.start === 0 && span.end === 3, span);
}

console.log("7) a heading glued onto the sentence before it (packSpeechChunks glues a");
console.log("   punctuated chunk with the heading that follows) spans TWO runs:");
{
  // DOM runs: <p>جمله دوم است.</p> then <h2>گام سه: اجرای دستور</h2>.
  // Each run alone is shorter than the 6-token anchor, so the old single-run
  // matcher returned null and the heading was never painted.
  const runs = [tokenize("جمله دوم است."), tokenize("گام سه: اجرای دستور")];
  const chunk = tokenize("جمله دوم است. گام سه: اجرای دستور");
  const spans = locateSpans(runs, chunk);
  check("a glued heading chunk resolves across runs", spans !== null, spans);
  check(
    "both the paragraph and the heading are covered",
    spans !== null && spans.length === 2 && spans[0].run === 0 && spans[1].run === 1,
    spans,
  );
  check(
    "each span covers its own run completely",
    spans !== null &&
      spans[0].start === runs[0][0].start &&
      spans[0].end === runs[0][runs[0].length - 1].end &&
      spans[1].start === runs[1][0].start &&
      spans[1].end === runs[1][runs[1].length - 1].end,
    spans,
  );
}

console.log("8) a short heading folded into its next chunk (normalizeSpeechChunks");
console.log("   carries <5-letter chunks forward) starts the span at the heading:");
{
  // DOM runs: <h2>نکته</h2> then <p>این نکته مهم است.</p>. The anchor spans
  // the runs, so the walk must START in the heading run.
  const runs = [tokenize("نکته"), tokenize("این نکته مهم است")];
  const chunk = tokenize("نکته این نکته مهم است.");
  const spans = locateSpans(runs, chunk);
  check("a folded short heading resolves across runs", spans !== null, spans);
  check(
    "the heading run is the first covered span",
    spans !== null && spans.length === 2 && spans[0].run === 0 && spans[0].end === runs[0][0].end,
    spans,
  );
}

console.log("9) a one-word coincidence with an earlier block never steals the match:");
{
  // The chunk opens with «جمله», which also opens an earlier paragraph; the
  // true source is the start whose prefix stays in one run longest.
  const runs = [
    tokenize("جمله اول است"),
    tokenize("جمله دوم است"),
    tokenize("گام سه: اجرای دستور"),
  ];
  const chunk = tokenize("جمله دوم است. گام سه: اجرای دستور");
  const spans = locateSpans(runs, chunk);
  check(
    "the walk with the longest in-run prefix wins",
    spans !== null && spans[0].run === 1 && !spans.some((s) => s.run === 0),
    spans,
  );
}

console.log("10) blocks the voice skips (dropped code fence) are hopped over:");
{
  // stripMarkdownForTts drops fenced code blocks, so the chunk text resumes
  // two runs later; the walk must skip the fence run and paint the rest.
  const runs = [
    tokenize("متن قبل از کد"),
    tokenize("const x = 42 completely different words"),
    tokenize("متن بعد از کد"),
  ];
  const chunk = tokenize("متن قبل از کد متن بعد از کد");
  const spans = locateSpans(runs, chunk);
  check(
    "the skipped block gets no span, both paragraphs do",
    spans !== null && spans.length === 2 && spans[0].run === 0 && spans[1].run === 2,
    spans,
  );
}

if (failed > 0) {
  console.error(`\n${failed} check(s) failed`);
  process.exit(1);
}
console.log("\nAll spoken-highlight checks passed");
