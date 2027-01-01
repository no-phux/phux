func key(_ written: String, _ usage: Int, _ language: String? = nil) -> String {
    KeyPlace.character(written, usage: usage, language: language)
}
// C, K and [ of a US keyboard, as Korean, Russian, Greek, Hebrew and Arabic layouts write them.
for written in ["ㅊ", "с", "ψ", "ב", "ؤ"] { precondition(key(written, 6) == "c", written) }
for written in ["ㅏ", "л", "κ", "ל", "ن"] { precondition(key(written, 14) == "k", written) }
precondition(key("х", 47) == "[" && key("₩", 53) == "`" && key("ק", 8) == "e")
precondition(key("С", 6) == "c", "with Shift")
precondition(key("لا", 5) == "b", "one key of an Arabic PC keyboard writes two letters")
precondition(key("", 51) == ";", "a dead key")

// Marks of ASCII where a US keyboard has a letter.
precondition(key(";", 20, "el") == "q" && key("/", 20, "he-IL") == "q" && key("'", 26, "he") == "w")
precondition(key(",", 16, "fr-FR") == "," && key("'", 20, "en-US") == "'" && key(",", 26) == ",")

// A layout with Latin letters says what its keys are.
precondition(key("a", 20, "fr-FR") == "a" && key("j", 6, "en-US") == "j" && key("C", 6) == "C")
precondition(key(",", 54, "ko-KR") == "," && key(".", 56, "ru") == ".")

// Keys that write no text, and modifiers.
precondition(key("UIKeyInputUpArrow", 82, "he") == "UIKeyInputUpArrow" && key("\r", 40, "he") == "\r")
precondition(key("", 224, "ko-KR") == "")
