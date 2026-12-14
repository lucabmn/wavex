import UIKit

final class AgentAvatarView: UIView {
    private let side: CGFloat
    private let label = UILabel()
    private let imageView = UIImageView()
    private var shownImage: String?

    private static let images = NSCache<NSString, UIImage>()

    init(side: CGFloat) {
        self.side = side
        super.init(frame: CGRect(x: 0, y: 0, width: side, height: side))
        layer.cornerRadius = side / 2
        clipsToBounds = true
        isAccessibilityElement = false
        label.textAlignment = .center
        label.adjustsFontSizeToFitWidth = true
        label.frame = bounds
        label.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(label)
        imageView.contentMode = .scaleAspectFill
        imageView.frame = bounds
        imageView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        imageView.isHidden = true
        addSubview(imageView)
    }

    convenience init(agent: AgentView, side: CGFloat) {
        self.init(side: side)
        show(agent)
    }

    /// A team's agent wears the same face as one of the person's own.
    convenience init(team agent: TeamAgentView, side: CGFloat) {
        self.init(side: side)
        show(name: agent.name, emoji: agent.emoji, image: agent.image, hue: agent.hue)
    }

    required init?(coder: NSCoder) { fatalError() }

    override var intrinsicContentSize: CGSize { CGSize(width: side, height: side) }

    override func sizeThatFits(_ size: CGSize) -> CGSize { intrinsicContentSize }

    func show(_ agent: AgentView) {
        show(name: agent.name, emoji: agent.emoji, image: agent.image, hue: agent.hue)
    }

    func show(name: String, emoji: String?, image: String?, hue hueName: String) {
        let hue = AgentLabels.hue(hueName)
        backgroundColor = hue.withAlphaComponent(0.18)
        if let emoji {
            label.text = emoji
            label.font = .systemFont(ofSize: side * 0.52)
        } else {
            label.text = name.trimmingCharacters(in: .whitespaces).first.map { String($0).uppercased() } ?? "?"
            label.font = Fonts.ui(.sansSemibold, side * 0.44)
            label.textColor = hue
        }
        let wanted = emoji == nil ? image : nil
        guard wanted != shownImage else { return }
        shownImage = wanted
        imageView.image = nil
        imageView.isHidden = true
        guard let wanted, let url = URL(string: wanted), url.scheme == "https" else { return }
        if let cached = Self.images.object(forKey: wanted as NSString) {
            imageView.image = cached
            imageView.isHidden = false
            return
        }
        Task { @MainActor [weak self] in
            guard let (data, _) = try? await URLSession.shared.data(from: url), let image = UIImage(data: data) else { return }
            Self.images.setObject(image, forKey: wanted as NSString)
            guard let self, self.shownImage == wanted else { return }
            self.imageView.image = image
            self.imageView.isHidden = false
        }
    }
}
