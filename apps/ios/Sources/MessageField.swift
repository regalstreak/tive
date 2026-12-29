import SwiftUI

/// Pictures on the clipboard, unless what was copied is text.
func copiedPictures() -> [Data] {
    let board = UIPasteboard.general
    guard board.hasImages, !board.hasStrings || board.hasURLs else { return [] }
    return (board.images ?? []).compactMap { $0.pngData() }
}

/// Where a message is written. That of SwiftUI cannot be pasted pictures into.
struct MessageField: UIViewRepresentable {
    let draft: Draft
    @Binding var focused: Bool
    let corrects: Bool
    let onPictures: ([Data]) -> Void

    static let font = UIFontMetrics(forTextStyle: .body).scaledFont(for: .systemFont(ofSize: 16.5))

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> Field {
        let field = Field()
        field.delegate = context.coordinator
        field.backgroundColor = .clear
        field.textContainerInset = .zero
        field.textContainer.lineFragmentPadding = 0
        field.font = Self.font
        field.textColor = UIColor(Color.ink)
        field.tintColor = UIColor(Color.accent)
        field.adjustsFontForContentSizeCategory = true
        field.accessibilityLabel = "Message"
        field.accessibilityIdentifier = "message"
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        field.hint.text = "Message Tive"
        field.hint.font = Self.font
        field.hint.textColor = UIColor(Color.muted)
        field.hint.isAccessibilityElement = false
        field.addSubview(field.hint)
        return field
    }

    func updateUIView(_ field: Field, context: Context) {
        context.coordinator.parent = self
        field.onPictures = onPictures
        let wanted: UITextAutocorrectionType = corrects ? .default : .no
        if field.autocorrectionType != wanted {
            (field.autocorrectionType, field.spellCheckingType) = (wanted, corrects ? .default : .no)
            if field.isFirstResponder { field.reloadInputViews() }
        }
        field.tintColor = UIColor(Color.accent)
        // While a keyboard composes a letter, the text is its own.
        if field.text != draft.text && field.markedTextRange == nil {
            field.text = draft.text
            field.selectedRange = NSRange(location: draft.at ?? draft.text.utf16.count, length: 0)
        }
        field.hint.isHidden = !draft.text.isEmpty
        if focused != field.isFirstResponder && context.coordinator.told != focused {
            context.coordinator.told = focused
            DispatchQueue.main.async { if focused { field.becomeFirstResponder() } else { field.resignFirstResponder() } }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView field: Field, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        let wanted = field.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        return CGSize(width: width, height: ceil(min(max(wanted, Self.font.lineHeight), Self.font.lineHeight * 8)))
    }

    final class Field: UITextView {
        let hint = UILabel()
        var onPictures: ([Data]) -> Void = { _ in }

        override func layoutSubviews() {
            super.layoutSubviews()
            hint.frame = CGRect(x: 0, y: 0, width: bounds.width, height: MessageField.font.lineHeight)
        }

        override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
            action == #selector(paste(_:)) && UIPasteboard.general.hasImages || super.canPerformAction(action, withSender: sender)
        }

        override func paste(_ sender: Any?) {
            let pictures = copiedPictures()
            if pictures.isEmpty { super.paste(sender) } else { onPictures(pictures) }
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: MessageField
        /// The focus that was last asked for or seen.
        var told = false

        init(_ parent: MessageField) { self.parent = parent }

        func textViewDidChange(_ view: UITextView) {
            parent.draft.text = view.text
            parent.draft.at = view.selectedRange.location
        }

        func textViewDidChangeSelection(_ view: UITextView) {
            if view.text == parent.draft.text && parent.draft.at != view.selectedRange.location { parent.draft.at = view.selectedRange.location }
        }

        func textViewDidBeginEditing(_ view: UITextView) { told = true; parent.focused = true }
        func textViewDidEndEditing(_ view: UITextView) { told = false; parent.focused = false }
    }
}
