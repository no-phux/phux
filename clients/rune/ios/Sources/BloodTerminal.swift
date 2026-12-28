import UIKit

@MainActor
final class BloodTerminal: UIView {
    let grid = BloodGrid(frame: .zero)
    let session: BloodSession
    var changeComputer: (() -> Void)?
    var openWorkspace: (() -> Void)?
    var openSession: (() -> Void)?
    var explainLink: ((String) -> Void)?
    let keyboard = BloodKeyboard()
    private let title = UILabel()
    private let detail = UILabel()
    private let dot = UIView()
    private let keys = UIStackView()
    private let draft = UITextView()
    private let composer = UIStackView()
    private let accent = UIColor(named: "AccentColor") ?? .systemMint
    private var control: UIButton?
    private var option: UIButton?
    private var writable = false
    private var computer: String
    private(set) var connected = false
    private(set) var state = "Connecting…"

    init(configuration: [String: Any]) {
        session = BloodSession(configuration)
        computer = configuration["name"] as? String ?? "Computer"
        super.init(frame: .zero)
        overrideUserInterfaceStyle = .dark
        backgroundColor = grid.backgroundColor
        title.text = (configuration["session"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "Terminal"
        install()
        bind()
        report(state, false)
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    private func bind() {
        grid.onResize = { [weak self] in self?.session.resize($0, $1, $2, $3) }
        grid.onTap = { [weak self] in self?.typeHere() }
        grid.onScroll = { [weak self] col, row, lines in
            let event = "\u{1b}[<\(lines > 0 ? 64 : 65);\(col);\(row)M"
            self?.session.type(String(repeating: event, count: min(40, abs(lines))), raw: true)
        }
        keyboard.onText = { [weak self] text in
            if text.hasPrefix("\u{1b}[200~"), text.hasSuffix("\u{1b}[201~") {
                self?.review(String(text.dropFirst(6).dropLast(6)))
            } else { self?.session.type(text) }
        }
        keyboard.copyScreen = { [weak self] in UIPasteboard.general.string = self?.grid.visibleText }
        keyboard.selectScreen = { [weak self] in self?.selectScreen() }
        keyboard.preedit = { [weak self] text in
            guard let self, writable else { return }
            detail.text = text.isEmpty ? computer : text
        }
        session.olderServer = { [weak self] in self?.openWorkspace?() }
        session.currentSession = { [weak self] in self?.title.text = $0 }
        session.render = { [weak self] in self?.grid.apply($0) == true }
        session.status = { [weak self] in self?.report($0, $1) }
        session.modifiers = { [weak self] mask in
            self?.control?.isSelected = mask & 1 != 0
            self?.option?.isSelected = mask & 2 != 0
        }
        session.link = { [weak self] in self?.explainLink?($0) }
        session.bell = { UIImpactFeedbackGenerator(style: .soft).impactOccurred() }
    }

    private func report(_ message: String, _ active: Bool) {
        state = message
        connected = active
        writable = active && message == "Connected"
        dot.backgroundColor = active ? .systemMint : .systemOrange
        detail.text = writable ? computer : message
        keys.isUserInteractionEnabled = writable
        keys.alpha = writable ? 1 : 0.55
        if !writable { endEditing(true) }
    }

    func pause() {
        keyboard.hide()
        endEditing(true)
        session.suspend()
        report("Paused", false)
    }

    private func typeHere() {
        guard writable else { return }
        if composer.isHidden { keyboard.show() } else { draft.becomeFirstResponder() }
    }

    private func button(_ name: String, _ symbol: String? = nil, _ run: @escaping () -> Void) -> UIButton {
        var style = UIButton.Configuration.plain()
        style.baseForegroundColor = .label
        style.contentInsets = .init(top: 0, leading: 3, bottom: 0, trailing: 3)
        if let symbol { style.image = UIImage(systemName: symbol) } else { style.title = name }
        let item = UIButton(configuration: style, primaryAction: UIAction { _ in run() })
        item.accessibilityLabel = name
        item.heightAnchor.constraint(equalToConstant: 44).isActive = true
        item.widthAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        return item
    }

    private func header() -> UIStackView {
        title.font = .preferredFont(forTextStyle: .headline)
        detail.font = .preferredFont(forTextStyle: .caption1)
        detail.textColor = .secondaryLabel
        let labels = UIStackView(arrangedSubviews: [title, detail])
        labels.axis = .vertical
        labels.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        dot.layer.cornerRadius = 4
        dot.widthAnchor.constraint(equalToConstant: 8).isActive = true
        dot.heightAnchor.constraint(equalToConstant: 8).isActive = true
        let more = button("Session options", "ellipsis.circle") {}
        more.menu = UIMenu(children: [
            UIAction(title: "Copy screen", image: UIImage(systemName: "doc.on.doc")) { [weak self] _ in
                UIPasteboard.general.string = self?.grid.visibleText
            },
            UIAction(title: "Reconnect", image: UIImage(systemName: "arrow.clockwise")) { [weak self] _ in
                self?.pause()
                self?.session.resume()
            },
            UIAction(title: "Change computer", image: UIImage(systemName: "desktopcomputer")) { [weak self] _ in
                self?.changeComputer?()
            },
            UIAction(title: "Full workspace", image: UIImage(systemName: "square.grid.2x2")) { [weak self] _ in
                self?.openWorkspace?()
            }
        ])
        more.showsMenuAsPrimaryAction = true
        let compose = button("Compose", "square.and.pencil") { [weak self] in self?.toggleDraft() }
        let picker = button("Sessions", "rectangle.stack") {}
        picker.showsMenuAsPrimaryAction = true
        picker.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] done in
            MainActor.assumeIsolated { done(self?.sessionActions() ?? []) }
        }])
        let header = UIStackView(arrangedSubviews: [dot, labels, picker, compose, more])
        header.spacing = 8
        header.alignment = .center
        return header
    }

    private func sessionActions() -> [UIMenuElement] {
        var items = session.sessions().map { row in
            let item = UIAction(title: row.name, state: row.active ? .on : .off) { [weak self] _ in
                if !row.active { self?.session.select(row.name) }
            }
            if row.blocked > 0 { item.subtitle = "\(row.blocked) waiting for you" }
            else if row.finished > 0 { item.subtitle = "\(row.finished) finished" }
            return item
        }
        items.append(UIAction(title: "Open by name", image: UIImage(systemName: "text.cursor")) { [weak self] _ in
            self?.openSession?()
        })
        return items
    }

    private func accessory() -> UIView {
        let glass = UIVisualEffectView(effect: UIGlassEffect())
        glass.layer.cornerRadius = 24
        glass.clipsToBounds = true
        let scroll = UIScrollView()
        scroll.showsHorizontalScrollIndicator = false
        let hide = button("Toggle keyboard", "keyboard") { [weak self] in
            guard let self else { return }
            if keyboard.visible || draft.isFirstResponder { endEditing(true) } else { typeHere() }
        }
        let row = UIStackView(arrangedSubviews: [hide, scroll])
        glass.contentView.addSubview(row)
        row.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(keys)
        keys.translatesAutoresizingMaskIntoConstraints = false
        keys.spacing = 2
        let content = scroll.contentLayoutGuide
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: glass.contentView.leadingAnchor, constant: 6),
            row.trailingAnchor.constraint(equalTo: glass.contentView.trailingAnchor, constant: -6),
            row.topAnchor.constraint(equalTo: glass.contentView.topAnchor, constant: 3),
            row.bottomAnchor.constraint(equalTo: glass.contentView.bottomAnchor, constant: -3),
            hide.widthAnchor.constraint(equalToConstant: 44),
            keys.topAnchor.constraint(equalTo: content.topAnchor), keys.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            keys.leadingAnchor.constraint(equalTo: content.leadingAnchor), keys.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            keys.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor)
        ])
        addKeys()
        return glass
    }

    private func addKeys() {
        let actions: [(UInt32, String, String?)] = [
            (4, "Esc", nil), (1, "Ctrl", nil), (5, "Tab", "arrow.right.to.line"),
            (6, "Left", "arrow.left"), (8, "Up", "arrow.up"), (7, "Down", "arrow.down"),
            (9, "Right", "arrow.right"), (2, "Alt", nil), (10, "Enter", "return"),
            (12, "Home", nil), (13, "End", nil), (14, "Page up", "chevron.up.2"), (15, "Page down", "chevron.down.2")
        ]
        for (code, name, icon) in actions {
            let key = button(name, icon) { [weak self] in self?.session.key(code) }
            if code == 1 { control = key }
            if code == 2 { option = key }
            key.configurationUpdateHandler = { [weak self] key in
                key.configuration?.baseForegroundColor = key.isSelected ? self?.accent : .label
                key.configuration?.background.backgroundColor = key.isSelected ? .tertiarySystemFill : .clear
            }
            keys.addArrangedSubview(key)
        }
    }

    private func toggleDraft() {
        composer.isHidden.toggle()
        if composer.isHidden { draft.resignFirstResponder() } else { draft.becomeFirstResponder() }
    }

    private func selectScreen() {
        guard draft.text.isEmpty else { return }
        review(grid.visibleText)
        draft.selectAll(nil)
    }

    private func review(_ text: String) {
        composer.isHidden = false
        draft.becomeFirstResponder()
        draft.insertText(text)
    }

    private func install() {
        draft.font = .preferredFont(forTextStyle: .body)
        draft.accessibilityLabel = "Draft"
        draft.layer.cornerRadius = 14
        draft.backgroundColor = .secondarySystemBackground
        draft.autocorrectionType = .no
        draft.smartQuotesType = .no
        draft.smartDashesType = .no
        draft.heightAnchor.constraint(equalToConstant: 88).isActive = true
        composer.addArrangedSubview(draft)
        composer.addArrangedSubview(button("Insert draft", "arrow.up.circle.fill") { [weak self] in
            guard let self, writable, !draft.text.isEmpty else { return }
            let text = draft.text.replacingOccurrences(of: "\u{1b}", with: "")
            session.type("\u{1b}[200~\(text)\u{1b}[201~", raw: true)
            draft.text = ""
            toggleDraft()
            typeHere()
        })
        composer.alignment = .bottom
        composer.isHidden = true
        let stack = UIStackView(arrangedSubviews: [header(), grid, composer, accessory()])
        stack.axis = .vertical
        stack.spacing = 6
        stack.translatesAutoresizingMaskIntoConstraints = false
        keyboard.frame = CGRect(x: 0, y: 0, width: 2, height: 2)
        addSubview(keyboard)
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: safeAreaLayoutGuide.topAnchor),
            stack.leadingAnchor.constraint(equalTo: safeAreaLayoutGuide.leadingAnchor, constant: 8),
            stack.trailingAnchor.constraint(equalTo: safeAreaLayoutGuide.trailingAnchor, constant: -8),
            stack.bottomAnchor.constraint(equalTo: keyboardLayoutGuide.topAnchor, constant: -6)
        ])
    }
}
