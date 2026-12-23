import UIKit

/// Puts the last dictation at the cursor. It never records: iOS stops a keyboard as soon as
/// it closes, which is exactly what dictating while moving between apps can't have.
final class KeyboardViewController: UIInputViewController {
    private let preview = UILabel()
    private let insert = UIButton(configuration: .filled())
    private var transcript: SharedTranscript?
    private var timer: Timer?

    override func viewDidLoad() {
        super.viewDidLoad()
        preview.numberOfLines = 3
        preview.font = .preferredFont(forTextStyle: .callout)
        preview.textColor = .secondaryLabel

        insert.configuration?.title = "Wstaw ostatnie dyktowanie"
        insert.configuration?.image = UIImage(systemName: "text.insert")
        insert.configuration?.imagePadding = 8
        insert.configuration?.baseBackgroundColor = .label
        insert.configuration?.baseForegroundColor = .systemBackground
        insert.addAction(UIAction { [weak self] _ in self?.insertTranscript() }, for: .touchUpInside)

        let globe = key("globe", label: "Następna klawiatura")
        globe.addTarget(self, action: #selector(handleInputModeList(from:with:)), for: .allTouchEvents)
        let space = key(nil, label: "Spacja") { $0.insertText(" ") }
        space.configuration?.title = "spacja"
        let delete = key("delete.left", label: "Usuń") { $0.deleteBackward() }
        let enter = key("return", label: "Nowa linia") { $0.insertText("\n") }
        let row = UIStackView(arrangedSubviews: [globe, space, delete, enter])
        row.spacing = 6

        let stack = UIStackView(arrangedSubviews: [preview, insert, row])
        stack.axis = .vertical
        stack.spacing = 10
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        let height = view.heightAnchor.constraint(equalToConstant: 216)
        height.priority = .defaultHigh
        NSLayoutConstraint.activate([
            height,
            stack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 10),
            stack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -10),
            stack.topAnchor.constraint(equalTo: view.topAnchor, constant: 12),
            stack.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -8),
            insert.heightAnchor.constraint(equalToConstant: 52),
            row.heightAnchor.constraint(equalToConstant: 46),
            globe.widthAnchor.constraint(equalToConstant: 52),
            delete.widthAnchor.constraint(equalToConstant: 52),
            enter.widthAnchor.constraint(equalToConstant: 52),
        ])
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        refresh()
        // A dictation may finish while the keyboard is already open.
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in self?.refresh() }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        timer?.invalidate()
    }

    private func refresh() {
        transcript = SharedTranscript.load()
        if let transcript {
            preview.text = transcript.text
        } else if !hasFullAccess {
            preview.text = "Włącz „Pełny dostęp” dla Loquary w Ustawieniach, żeby wstawiać tekst jednym dotknięciem."
        } else {
            preview.text = "Tu pojawi się Twoje ostatnie dyktowanie."
        }
        insert.isEnabled = transcript != nil || hasFullAccess
        insert.configuration?.title = transcript == nil ? "Wstaw ze schowka" : "Wstaw ostatnie dyktowanie"
    }

    private func insertTranscript() {
        if let text = transcript?.text ?? UIPasteboard.general.string { textDocumentProxy.insertText(text) }
    }

    private func key(_ symbol: String?, label: String, action: ((UITextDocumentProxy) -> Void)? = nil) -> UIButton {
        let button = UIButton(configuration: .gray())
        if let symbol { button.configuration?.image = UIImage(systemName: symbol) }
        button.configuration?.baseForegroundColor = .label
        button.accessibilityLabel = label
        if let action {
            button.addAction(
                UIAction { [weak self] _ in self.map { action($0.textDocumentProxy) } }, for: .touchUpInside)
        }
        return button
    }
}
