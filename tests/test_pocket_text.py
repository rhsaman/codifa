import os
import sys

sys.path.insert(
    0,
    os.path.join(
        os.path.dirname(os.path.abspath(__file__)),
        "..",
        "src-tauri",
        "local-models-server",
    ),
)

import pocket_text
from pocket_text import spoken_form_fa as sp

# The core invariant: cilla's tokenizer knows ONE alphabet. Nothing Latin,
# no digit glyph, no emoji, no stray math symbol may ever survive.
ZWNJ = "\u200c"
ALPHABET = set(pocket_text.PERSIAN_LETTERS + ZWNJ + pocket_text.KEPT_PUNCT + " ")


def assert_speakable(text):
    out = sp(text)
    stray = sorted({c for c in out if c not in ALPHABET})
    assert not stray, f"{text!r} -> {out!r}: not in the model alphabet: {stray}"
    return out


# Pure Persian prose passes through (only folding may touch it).
assert sp("سلام، حال شما چطور است؟") == "سلام، حال شما چطور است؟"

# ZWNJ is phonemically meaningful — never stripped.
assert sp("می‌روم") == "می‌روم"

# Arabic letter variants fold onto the Persian spelling the model was trained on.
assert sp("كلمات ي كامل") == "کلمات ی کامل"

# Known tech words get their Persian spoken form (mirrors SPOKEN_TERMS in tts.ts).
assert sp("از docker و python استفاده کن") == "از داکر و پایتون استفاده کن"

# Unknown Latin words are transliterated, never passed raw, never silenced.
out = assert_speakable("از vite برای build استفاده کن")
assert "vite" not in out and "وایت" in out, out
assert "بیلد" in out, out

# A Latin letter must NEVER survive: consonants map through the full table.
for word in ("localhost", "kubernetes", "running", "install", "users", "can", "use"):
    out = assert_speakable(word)
    assert not any(c.isascii() and c.isalpha() for c in out), (word, out)

# File extensions: the dot is spoken as «نقطه».
out = assert_speakable("فایل bundle.rs را ببین")
assert "باندل نقطه آر اس" in out, out

# ALL-CAPS acronyms and single letters are spelled out.
assert sp("API و CLI") == "ای پی آی و سی ال آی"
out = assert_speakable("x = 5 و y = 10")
assert "اکس مساوی پنج" in out and "وای مساوی ده" in out, out

# Digits: all three systems become Persian number words.
assert sp("پورت 8000") == "پورت هشت هزار"
assert sp("نسخه 3.5") == "نسخه سه ممیز پنج دهم"
assert "دویست" in sp("۲۰۰") and "دویست" in sp("٢٠٠")
out = assert_speakable("50٪ تخفیف")
assert "پنجاه درصد" in out, out

# Leading-zero runs are read one digit at a time (phone numbers, ids).
assert sp("0912").startswith("صفر نه یک دو"), sp("0912")

# Huge digit strings are digit-by-digit too, never a monster number word.
out = sp("1" * 13)
assert "صفر نه" not in out and out.count("یک") == 13, out

# Symbols become their spoken word.
assert "&" not in sp("docker & kubernetes") and "و" in sp("docker & kubernetes")

# URLs and emails collapse to a name instead of letter-soup.
out = sp("سلام https://example.com/a/b اینجا")
assert "لینک" in out and "example" not in out, out
out = sp("تماس با ali@example.com")
assert "ایمیل" in out and "ali" not in out, out

# Emoji, punctuation noise and invisible marks never reach the model.
out = assert_speakable("😊 عالی بود — ممنون از تو")
assert "عالی بود ممنون" in out, out
assert sp("خوب نیست\tوگرنه") == "خوب نیست وگرنه"

# All-noise input normalizes to empty so the server can refuse it, not babble.
assert sp("😊 😊") == ""
assert sp("---") == ""
assert sp("") == ""

# None-safety for callers that hand a null through.
assert sp(None) == ""

# The number helper matches the model's own normalization conventions.
assert pocket_text.number_to_words_fa(1402) == "هزار و چهارصد و دو"
assert pocket_text.number_to_words_fa(0) == "صفر"

print("pocket text tests passed")
