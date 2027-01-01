/// The raw document after each call of the Korean keyboard, and what stands in the terminal by then.
func types(_ documents: [String]) -> String {
    var (typed, line) = (TypedHangul(), "")
    for now in documents {
        let (erased, added) = typed.take(now)
        line.removeLast(erased)
        line += added
    }
    return line
}
precondition(types(["ㅎ", "", "하", "", "한", "한ㄱ", "한", "한구", "한", "한국"]) == "한국")
precondition(types(["다", "달", "닭", "달기"]) == "달기")
precondition(types(["하", "한", "하", "ㅎ", ""]) == "")

var typed = TypedHangul()
precondition(typed.take("한") == (0, "한") && typed.text == "한")
precondition(typed.take("한 ") == (0, " ") && typed.text == "", "a space ends what can still change")
precondition(typed.take("ls 하") == (0, "ls 하") && typed.text == "하")
precondition(typed.take("하日本") == (0, "日本") && typed.text == "")
precondition(typed.take(String(repeating: "가", count: 65)).added.count == 65 && typed.text.count == 8)
