
}
let board = UIPasteboard.general
let cap = Attachments.maximumBytes
precondition(cap == 48 * 1024 * 1024, "phone-side admission contract")
let oversized = Data(repeating: 1, count: cap + 1)
board.image = UIImage(jpeg: oversized)
precondition(Attachments.pasted() == nil, "fallback JPEG must obey the cap")
board.image = UIImage(jpeg: Data())
precondition(Attachments.pasted() == nil, "empty JPEG is not a file")
board.values["png"] = Data()
precondition(Attachments.pasted() == nil, "empty direct bytes are not a file")
board.values["png"] = oversized
board.image = UIImage(jpeg: Data([1, 2]))
precondition(Attachments.pasted()?.data == Data([1, 2]), "bounded fallback is allowed")
precondition(Attachments.pasted()?.fileExtension == "jpg")
board.values["png"] = Data(repeating: 1, count: cap)
precondition(Attachments.pasted()?.data.count == cap, "cap is inclusive")
precondition(Attachments.pasted()?.fileExtension == "png")
board.hasImages = false
precondition(Attachments.pasted() == nil)
