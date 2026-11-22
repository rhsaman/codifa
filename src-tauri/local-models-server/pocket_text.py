"""Persian speech preparation for the pocket TTS engine (cilla-lite).

cilla is a PERSIAN-ONLY model. Its own manifest tooling refuses any utterance
holding a Latin letter (`reject_reason -> "latin_script"`), and its tokenizer
was trained on exactly one alphabet: the 32 Persian letters + ZWNJ, the
punctuation in `KEPT_PUNCT`, and the space. Anything else that reaches
`generate_audio` is read as garbage — a mixed sentence like «از vite استفاده
کن» came out as babble around the Latin part, and a bare "x = 5" was noise.

The app rewrites the KNOWN Latin tech words before they leave the renderer
(`spokenForm` in src/lib/tts.ts) and passes pure-Latin sentences through
untouched, because the other engine (OmniVoice) reads English natively. The
pocket engine cannot, so THIS module is the last gate in front of it and must
handle everything the app left behind:

  - every Latin run: known tech words -> their Persian spoken form, ALL-CAPS
    acronyms and single letters spelled out, the rest phonetically
    transliterated (digraph rules; imperfect but pronounceable — never babble)
  - every digit system (Latin, Persian, Arabic-Indic) -> Persian number words
  - common symbols (@ % $ & + = # …) -> their spoken Persian word
  - Arabic letter variants folded onto Persian ones, diacritics dropped
  - a final sweep that REPLACES every character outside the model alphabet
    with a space, so a stray emoji or math glyph can never reach the tokenizer

Stdlib-only on purpose, like `pocket_config`: the server imports it at request
time and the tests import it without pulling in FastAPI or torch.
"""

from __future__ import annotations

import re

__all__ = ["spoken_form_fa", "number_to_words_fa"]

ZWNJ = "‌"

# The 32 letters of the Persian alphabet — the model's whole letter vocabulary.
PERSIAN_LETTERS = "آابپتثجچحخدذرزژسشصضطظعغفقکگلمنوهی" + "ئ"
# Punctuation that carries prosody and survives into the tokenizer.
KEPT_PUNCT = ".،؛؟!:"
_ALLOWED = set(PERSIAN_LETTERS + ZWNJ + KEPT_PUNCT + " ")

# Bidi controls, BOM, soft hyphen and the other zero-width marks — everything
# EXCEPT U+200C (the ZWNJ), which is phonemically meaningful in Persian:
# «می‌رود» is one word, «می رود» is two. Explicit escapes: these characters
# are invisible in source and a literal class cannot be reviewed.
INVISIBLES = re.compile(
    "[\u200b\u200d\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff\u00ad]"
)
# Harakat, tashdid, sukun, superscript alef, small quranic marks — no reader
# pronounces them separately.
DIACRITICS = re.compile("[\u064b-\u065f\u0670\u0610-\u061a\u06d6-\u06ed]")

# Arabic codepoints that look identical to Persian ones but are different
# characters to the tokenizer (same folding the model's training used).
CHAR_MAP = {
    "ي": "ی", "ى": "ی", "ۍ": "ی", "ې": "ی",
    "ك": "ک", "ڪ": "ک",
    "ة": "ه", "ۀ": "ه", "ۂ": "ه", "ۃ": "ه",
    "أ": "ا", "إ": "ا", "ٱ": "ا", "ٲ": "ا", "ٳ": "ا",
    "ؤ": "و",
    "ء": "",   # bare hamza is not spoken on its own
    "ـ": "",   # tatweel
}

# ── Latin → Persian spoken form ──────────────────────────────────────────────

# Tech words a Persian speaker says in Persian letters. Mirrors SPOKEN_TERMS
# in src/lib/tts.ts (the app rewrites these first; the dictionary matters here
# for the pure-Latin sentences the app passes through, and for direct API
# callers). Add a word here when cilla reads it wrong.
SPOKEN_WORDS = {
    "api": "ای پی آی", "cli": "سی ال آی", "json": "جیسون", "plugin": "پلاگین",
    "plugins": "پلاگین‌ها", "bundle": "باندل", "code": "کد", "file": "فایل",
    "files": "فایل‌ها", "server": "سرور", "client": "کلاینت", "github": "گیت‌هاب",
    "git": "گیت", "docker": "داکر", "python": "پایتون", "javascript": "جاوااسکریپت",
    "typescript": "تایپ‌اسکریپت", "react": "ری‌اکت", "rust": "راست", "tauri": "توری",
    "electron": "الکترون", "node": "نود", "npm": "ان پی ام", "http": "اچ تی تی پی",
    "https": "اچ تی تی پی اس", "url": "یو آر ال", "html": "اچ تی ام ال",
    "css": "سی اس اس", "sql": "اس کیو ال", "ui": "یو آی", "ux": "یو اکس",
    "ai": "ای آی", "tts": "تی تی اس", "stt": "اس تی تی", "bug": "باگ",
    "debug": "دیباگ", "commit": "کامیت", "branch": "برنچ", "merge": "مرج",
    "build": "بیلد", "deploy": "دیپلوی", "app": "اپ", "chat": "چت", "token": "توکن",
    "prompt": "پرامپت", "model": "مدل", "provider": "پروایدر", "endpoint": "اندپوینت",
    "command": "کامند", "slash": "اسلش", "terminal": "ترمینال", "error": "ارور",
    "log": "لاگ", "config": "کانفیگ", "tool": "تول", "agent": "ایجنت",
    "create": "کریت", "root": "روت", "body": "بادی", "bluetooth": "بلوتوث",
    "wifi": "وای‌فای", "windows": "ویندوز", "mac": "مک", "macos": "مک‌اواس",
    "linux": "لینوکس", "ios": "آی‌اواس", "android": "اندروید", "rs": "آر اس",
    "ts": "تی اس", "tsx": "تی اس اکس", "js": "جی اس", "py": "پای", "md": "ام دی",
    # Everyday English function words: cilla reads whole English sentences too,
    # and these give the transliterator anchors it cannot guess.
    "the": "د", "and": "اند", "is": "ایز", "are": "آر", "you": "یو",
    "for": "فور", "with": "ویت", "this": "دیس", "that": "دت", "from": "فرام",
    "not": "نات", "ok": "اوکی", "okay": "اوکی", "yes": "یس", "no": "نو",
    "hello": "هلو", "please": "پلیز", "thanks": "تنکس", "welcome": "ولکام",
    # Words a Persian speaker always says in Persian letters — the digraph
    # transliterator approximates most of these wrong («email» -> «ایمایل»).
    "email": "ایمیل", "browser": "براوزر", "screen": "اسکرین", "keyboard": "کیبورد",
    "mouse": "ماوس", "download": "دانلود", "upload": "آپلود", "update": "آپدیت",
    "install": "اینستال", "delete": "دیلیت", "folder": "فولدر", "network": "نتورک",
    "password": "پسورد", "account": "اکانت", "message": "مسیج", "phone": "فون",
    "laptop": "لپ‌تاپ", "internet": "اینترنت", "website": "وب‌سایت", "site": "سایت",
    "google": "گوگل", "chrome": "کروم", "youtube": "یوتیوب", "telegram": "تلگرام",
    "whatsapp": "واتساپ", "instagram": "اینستاگرام", "link": "لینک", "cache": "کش",
    "crash": "کرش", "restart": "ریستارت", "version": "ورژن", "video": "ویدیو",
    "audio": "اودیو", "image": "ایمیج", "text": "تکست", "voice": "ویس",
}

# How a Persian speaker NAMES each Latin letter (spelled-out acronyms).
LETTER_NAMES = {
    "a": "ای", "b": "بی", "c": "سی", "d": "دی", "e": "ای", "f": "اف", "g": "جی",
    "h": "ایچ", "i": "آی", "j": "جی", "k": "کی", "l": "ال", "m": "ام", "n": "ان",
    "o": "او", "p": "پی", "q": "کیو", "r": "آر", "s": "اس", "t": "تی", "u": "یو",
    "v": "وی", "w": "دابلیو", "x": "اکس", "y": "وای", "z": "زد",
}

# Letter-pair sounds, longest first. Ordered before the single-letter pass.
_DIGRAPHS = [
    ("ough", "او"), ("augh", "اف"), ("tion", "شن"), ("sion", "ژن"),
    ("tch", "چ"), ("sch", "سک"), ("ght", "ت"),
    ("sh", "ش"), ("ch", "چ"), ("th", "ت"), ("ph", "ف"), ("kh", "خ"),
    ("ck", "ک"), ("qu", "کو"), ("ng", "نگ"), ("nk", "نک"), ("wh", "و"),
    ("ee", "ی"), ("ea", "ی"), ("oo", "و"), ("ou", "او"), ("ow", "او"),
    ("oa", "و"), ("oi", "وی"), ("oy", "وی"), ("ai", "ای"), ("ay", "ای"),
    ("au", "او"), ("aw", "او"), ("ei", "ای"), ("ey", "ای"), ("ie", "ی"),
    ("ue", "و"), ("ui", "و"),
]
_VOWELS = "aeiou"
# The "magic e": C-V-C-e reads the vowel long and the e stays silent
# (time -> تایم, node -> نوود, file -> فایل).
_MAGIC_E = {"a": "ای", "e": "ی", "i": "ای", "o": "او", "u": "یو"}
_DOUBLED = re.compile(r"([bcdfgklmnprstvz])\1+")

_LATIN_WORD = re.compile(r"[A-Za-z][A-Za-z0-9'+-]*")
_STANDALONE_ACRONYM = re.compile(r"(?<![A-Za-z])([A-Z]{2,5})(?![A-Za-z])")
_STANDALONE_LETTER = re.compile(r"(?<![A-Za-z])([A-Za-z])(?![A-Za-z])")


def _translit_word(word: str) -> str:
    """One Latin word as Persian letters — best effort, always pronounceable."""
    lw = word.lower()
    hit = SPOKEN_WORDS.get(lw)
    if hit:
        return hit
    lw = _DOUBLED.sub(r"\1", lw)
    # magic-e first: "file" must become فایل, not ف‌ی‌ل‌ه.
    m = re.fullmatch(r"([bcdfghjklmnpqrstvwxz])([aeiou])([bcdfghjklmnpqrstvwxz])e", lw)
    if m:
        return (
            _single(m.group(1)) + _MAGIC_E[m.group(2)] + _single(m.group(3))
        ).strip() or lw
    lw = re.sub(r"gh$", "", lw)          # silent as in "high"
    out: list[str] = []
    i = 0
    while i < len(lw):
        c = lw[i]
        nxt = lw[i + 1] if i + 1 < len(lw) else ""
        # An initial cluster a Persian speaker just skips ("knife", "psychology").
        if i == 0 and lw.startswith("kn", i):
            out.append("ن"); i += 2; continue
        if i == 0 and lw.startswith("wr", i):
            out.append("ر"); i += 2; continue
        if i == 0 and lw.startswith("ps", i):
            out.append("س"); i += 2; continue
        for pair, sound in _DIGRAPHS:
            if lw.startswith(pair, i):
                out.append(sound)
                i += len(pair)
                break
        else:
            if c == "e":
                # Medial/final e is the schwa Persian spelling leaves out
                # ("hello" -> هلو, "get" -> گت); word-initial it is «ای»
                # ("email" -> ایمیل).
                out.append("ای" if i == 0 else "")
            elif c == "c":
                out.append("س" if nxt in "eiy" else "ک")
            elif c == "x":
                out.append("کس" if nxt == "" else "ز")
            elif c in _VOWELS:
                out.append({"a": "ا", "i": "ی", "o": "و", "u": "و"}.get(c, ""))
            elif c == "y":
                out.append("ی")
            elif c.isalpha():
                # Every remaining consonant through the full table — a Latin
                # letter must NEVER survive into the output (the sweep would
                # only silence it, "use" would come out as «و»).
                out.append(_single(c))
            # digits and punctuation inside the token are kept for later passes
            else:
                out.append(c)
            i += 1
    return "".join(out).strip()


def _single(letter: str) -> str:
    return {
        "a": "ا", "b": "ب", "c": "ک", "d": "د", "e": "ه", "f": "ف", "g": "گ",
        "h": "ه", "i": "ی", "j": "ج", "k": "ک", "l": "ل", "m": "م", "n": "ن",
        "o": "و", "p": "پ", "q": "ک", "r": "ر", "s": "س", "t": "ت", "u": "و",
        "v": "و", "w": "و", "x": "کس", "y": "ی", "z": "ز",
    }.get(letter.lower(), letter)


def _latin_to_persian(text: str) -> str:
    """Rewrite EVERY Latin run in `text` into letters cilla can pronounce."""
    if not re.search(r"[A-Za-z]", text):
        return text
    out = _STANDALONE_ACRONYM.sub(
        lambda m: " " + " ".join(LETTER_NAMES[c] for c in m.group(1).lower()) + " ",
        text,
    )
    out = _STANDALONE_LETTER.sub(
        lambda m: " " + LETTER_NAMES[m.group(1).lower()] + " ", out
    )
    # A dot BETWEEN letters is an extension, not a sentence end ("bundle.rs"):
    # spoken as «نقطه», exactly how the app rewrites it (letters only — a dot
    # between digits is a decimal point for the number pass below).
    out = re.sub(r"([A-Za-z])\.(?=[A-Za-z])", r"\1 نقطه ", out)
    return _LATIN_WORD.sub(lambda m: f" {_translit_word(m.group(0))} ", out)


# ── Numbers ───────────────────────────────────────────────────────────────────

_ONES = ["", "یک", "دو", "سه", "چهار", "پنج", "شش", "هفت", "هشت", "نه"]
_TEENS = ["ده", "یازده", "دوازده", "سیزده", "چهارده", "پانزده", "شانزده",
          "هفده", "هجده", "نوزده"]
_TENS = ["", "", "بیست", "سی", "چهل", "پنجاه", "شصت", "هفتاد", "هشتاد", "نود"]
_HUNDREDS = ["", "صد", "دویست", "سیصد", "چهارصد", "پانصد", "ششصد", "هفتصد",
             "هشتصد", "نهصد"]
_SCALES = [(10**12, "تریلیون"), (10**9, "میلیارد"), (10**6, "میلیون"), (10**3, "هزار")]
_FRACTION_UNITS = {1: "دهم", 2: "صدم", 3: "هزارم"}
# Above this many digits a run is read one digit at a time (phone numbers,
# ids, timestamps) — what a speaker actually does.
MAX_NUMBER_DIGITS = 12

# Persian (۰-۹) and Arabic-Indic (٠-٩) digits folded onto Latin ones first.
_DIGIT_FOLD = str.maketrans(
    {chr(0x06F0 + i): str(i) for i in range(10)}
    | {chr(0x0660 + i): str(i) for i in range(10)}
)
_NUMBER = re.compile(r"\d+(?:\.\d+)?")


def number_to_words_fa(n: int) -> str:
    """A non-negative integer as Persian words («1402» -> «هزار و چهارصد و دو»)."""
    if n == 0:
        return "صفر"
    parts: list[str] = []
    for value, name in _SCALES:
        if n >= value:
            count = n // value
            n %= value
            # «هزار» rather than «یک هزار», but «یک میلیون» is the normal form.
            head = "" if (count == 1 and value == 10**3) else _under_thousand(count) + " "
            parts.append(f"{head}{name}".strip())
    if n > 0:
        parts.append(_under_thousand(n))
    return " و ".join(parts)


def _under_thousand(n: int) -> str:
    parts: list[str] = []
    if n >= 100:
        parts.append(_HUNDREDS[n // 100])
        n %= 100
    if n >= 20:
        parts.append(_TENS[n // 10])
        n %= 10
    if 10 <= n < 20:
        parts.append(_TEENS[n - 10])
        n = 0
    if n > 0:
        parts.append(_ONES[n])
    return " و ".join(parts)


def _digits_one_by_one(digits: str) -> str:
    return " ".join("صفر" if d == "0" else _ONES[int(d)] for d in digits)


def _number_token(match: re.Match) -> str:
    whole, _, frac = match.group(0).partition(".")
    # A leading zero marks a spoken digit string (phone numbers, ids): one
    # digit at a time, never «هزار و نهصد و دو» for ۰۹۱۲.
    if len(whole) > MAX_NUMBER_DIGITS or (whole.startswith("0") and len(whole) > 1):
        spoken = _digits_one_by_one(whole)
        if frac:
            spoken += " ممیز " + _digits_one_by_one(frac)
        return " " + spoken + " "
    words = number_to_words_fa(int(whole))
    if frac:
        frac = frac.rstrip("0")
        unit = _FRACTION_UNITS.get(len(frac))
        if unit:
            words += " ممیز " + number_to_words_fa(int(frac)) + " " + unit
        else:
            words += " ممیز " + _digits_one_by_one(frac)
    return " " + words + " "


# ── Symbols and punctuation ───────────────────────────────────────────────────

# Spoken words, applied after digits so «۵۰٪» lands as «پنجاه درصد».
SYMBOL_WORDS = {
    "%": " درصد", "٪": " درصد", "&": " و ", "@": " ات ", "$": " دلار ",
    "€": " یورو ", "£": " پوند ", "+": " پلاس ", "=": " مساوی ", "#": " هشتگ ",
}

# Everything else folds onto the small set that survives into the tokenizer
# (same mapping the model's training used): prosody stays, noise becomes space.
PUNCT_MAP = {
    ",": "،", "?": "؟", ";": "؛", "…": ".", "٫": ".",
    "٬": " ", "»": " ", "«": " ", "“": " ", "”": " ", "‘": " ", "’": " ",
    '"': " ", "'": " ", "`": " ", "(": " ", ")": " ", "[": " ", "]": " ",
    "{": " ", "}": " ", "–": " ", "—": " ", "−": " ", "-": " ", "‐": " ",
    "/": " ", "\\": " ", "*": " ", "_": " ", "|": " ", "×": " ", "<": " ",
    ">": " ", "^": " ", "~": " ",
}

_URL = re.compile(r"https?://\S+", re.IGNORECASE)
_EMAIL = re.compile(r"\S+@\S+\.\S+")
# Paths and file:line refs are noise when spoken — dropped whole, as the app
# does. LATIN-only by design: the Persian «و/یا» is prose and must survive.
_PATH = re.compile(r"[A-Za-z0-9._@-]+(?:/[A-Za-z0-9._@-]+)+(?::\d+(?:[-–]\d+)?)?")


def spoken_form_fa(text: str) -> str:
    """Everything cilla must never see raw, fixed: Persian-only speech text out."""
    out = text or ""
    out = INVISIBLES.sub("", out)
    out = DIACRITICS.sub("", out)
    for src, dst in CHAR_MAP.items():
        out = out.replace(src, dst)
    out = _URL.sub(" لینک ", out)
    out = _EMAIL.sub(" ایمیل ", out)
    out = _PATH.sub(" ", out)
    out = _latin_to_persian(out)
    out = out.translate(_DIGIT_FOLD)
    out = _NUMBER.sub(_number_token, out)
    for sym, word in SYMBOL_WORDS.items():
        out = out.replace(sym, word)
    for src, dst in PUNCT_MAP.items():
        out = out.replace(src, dst)
    # Last gate: the tokenizer knows one alphabet; anything else is babble.
    out = "".join(c if c in _ALLOWED else " " for c in out)
    return re.sub(r"\s+", " ", out).strip()
