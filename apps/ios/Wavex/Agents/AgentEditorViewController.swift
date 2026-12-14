import UIKit

/// Making an agent, and changing one of the person's own: its name, what it
/// is for, its face, its group and its instructions; where a new one runs;
/// the model its chats start with. What is set seldom (what it may do
/// unasked, its voice, whether it is the chief, the apps and servers it may
/// use) is folded away, as on the desktop.
final class AgentEditorViewController: UIViewController, UITextViewDelegate {
    private let app: AppModel
    private let agentId: String?
    private let onSaved: (String) -> Void
    private var form: AgentForm
    private let owner: CoreClient?
    private let creationId = UUID().uuidString.lowercased()
    private var attempted = false
    private var offer: CloudAgentOffer?
    private var refusal: String?
    private var checkingHome: String?
    private var cloudTurn = 0
    private var connectionToken: AnyObject?
    private var workspaceToken: AnyObject?

    private enum Load<T> {
        case idle
        case loading
        case loaded(T)
        case failed(String)
    }

    private var homes: [AgentHome] = []
    private var harnesses: Load<[HarnessInfo]> = .idle
    private var models: Load<[ModelInfo]> = .idle
    private var servers: Load<[McpServerInfo]> = .idle
    private var catalogTurn = 0
    private var serversTurn = 0
    private var integrations: IntegrationsView?
    /// Integrations was opened from here: what is connected is read again on the way back.
    private var leftForIntegrations = false
    private var more = false
    private var busy = false
    private var unnamed = false
    private var problem: String?

    private let scroll = UIScrollView()
    private let content = UIStackView()
    private let problemLabel = UILabel()
    private let nameField = UITextField()
    private let nameError = UILabel()
    private let roleField = UITextField()
    private let emojiField = UITextField()
    private let groupButton = UIButton(configuration: .plain())
    private let instructionsView = UITextView()
    private let instructionsPlaceholder = UILabel()
    private let counter = UILabel()
    private let dynamic = UIStackView()

    init(app: AppModel, agent: AgentView?, onSaved: @escaping (String) -> Void) {
        self.app = app
        owner = app.client
        agentId = agent?.id
        self.onSaved = onSaved
        form = agent.map(AgentForm.init(agent:)) ?? AgentForm()
        super.init(nibName: nil, bundle: nil)
        title = agent == nil ? "New agent" : "Edit agent"
    }

    required init?(coder: NSCoder) { fatalError() }

    private var making: Bool { agentId == nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.background
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.leftBarButtonItem = UIBarButtonItem(systemItem: .cancel, primaryAction: UIAction { [weak self] _ in self?.dismiss(animated: true) })
        let save = UIBarButtonItem(title: making ? "Create" : "Save", primaryAction: UIAction { [weak self] _ in self?.save() })
        save.style = .done
        save.accessibilityIdentifier = "agent-edit-save"
        navigationItem.rightBarButtonItem = save
        isModalInPresentation = true

        homes = app.agentHomes()
        if making {
            // A new one starts on the computer new agents go to; the person
            // may pick another, or let Wavex pick when it is made.
            form.homeDeviceId = homes.first(where: { $0.isDefault && $0.runsAgents })?.deviceId
        }
        integrations = app.integrations()

        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.keyboardDismissMode = .interactive
        scroll.alwaysBounceVertical = true
        scroll.accessibilityIdentifier = "agent-editor"
        view.addSubview(scroll)
        content.axis = .vertical
        content.spacing = 8
        content.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(content)
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: view.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
            scroll.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            content.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor, constant: 12),
            content.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor, constant: -32),
            content.leadingAnchor.constraint(equalTo: scroll.frameLayoutGuide.leadingAnchor, constant: 16),
            content.trailingAnchor.constraint(equalTo: scroll.frameLayoutGuide.trailingAnchor, constant: -16),
        ])

        problemLabel.font = Fonts.ui(.sansMedium, 14)
        problemLabel.textColor = Palette.danger
        problemLabel.numberOfLines = 0
        problemLabel.accessibilityIdentifier = "agent-edit-problem"
        problemLabel.isHidden = true
        content.addArrangedSubview(problemLabel)

        buildIdentity()
        dynamic.axis = .vertical
        dynamic.spacing = 8
        content.addArrangedSubview(dynamic)
        rebuild()
        loadCatalog()
        connectionToken = app.observe { [weak self] in self?.checkCloud() }
        workspaceToken = app.observeWorkspace { [weak self] in self?.checkCloud() }
        checkCloud(force: true)
        Task { @MainActor [weak self] in
            guard let self else { return }
            await self.app.refreshIntegrations()
            self.integrations = self.app.integrations()
            self.rebuild()
        }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        guard leftForIntegrations else { return }
        leftForIntegrations = false
        integrations = app.integrations()
        rebuild()
    }

    // MARK: Building

    private func header(_ text: String) -> UIView {
        let label = UILabel()
        label.text = text.uppercased()
        label.font = Fonts.ui(.sansMedium, 12)
        label.textColor = Palette.secondary
        let holder = UIView()
        label.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(label)
        NSLayoutConstraint.activate([
            label.topAnchor.constraint(equalTo: holder.topAnchor, constant: 16),
            label.bottomAnchor.constraint(equalTo: holder.bottomAnchor),
            label.leadingAnchor.constraint(equalTo: holder.leadingAnchor, constant: 16),
            label.trailingAnchor.constraint(equalTo: holder.trailingAnchor, constant: -16),
        ])
        return holder
    }

    private func note(_ text: String, tone: UIColor = Palette.secondary, id: String? = nil) -> UILabel {
        let label = UILabel()
        label.text = text
        label.font = Fonts.ui(.sans, 13)
        label.textColor = tone
        label.numberOfLines = 0
        label.accessibilityIdentifier = id
        return label
    }

    /// A rounded card of rows, with a hairline between each.
    private func card(_ rows: [UIView]) -> UIView {
        let box = UIView()
        box.backgroundColor = Palette.elevated
        box.layer.cornerRadius = 22
        box.layer.cornerCurve = .continuous
        let stack = UIStackView()
        stack.axis = .vertical
        stack.translatesAutoresizingMaskIntoConstraints = false
        box.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: box.topAnchor, constant: 4),
            stack.bottomAnchor.constraint(equalTo: box.bottomAnchor, constant: -4),
            stack.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: 16),
            stack.trailingAnchor.constraint(equalTo: box.trailingAnchor, constant: -16),
        ])
        for (i, row) in rows.enumerated() {
            if i > 0 {
                let line = UIView()
                line.backgroundColor = Palette.hairline
                line.translatesAutoresizingMaskIntoConstraints = false
                line.heightAnchor.constraint(equalToConstant: 1 / max(view.traitCollection.displayScale, 1)).isActive = true
                stack.addArrangedSubview(line)
            }
            stack.addArrangedSubview(row)
        }
        return box
    }

    /// A row with a title above what it holds.
    private func labeled(_ title: String, _ body: UIView, below: [UIView] = []) -> UIView {
        let label = UILabel()
        label.text = title
        label.font = Fonts.ui(.sans, 13)
        label.textColor = Palette.secondary
        let stack = UIStackView(arrangedSubviews: [label, body] + below)
        stack.axis = .vertical
        stack.spacing = 4
        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 10, leading: 0, bottom: 10, trailing: 0)
        return stack
    }

    private func styleField(_ field: UITextField, placeholder: String, id: String) {
        field.font = Fonts.ui(.sans, 17)
        field.textColor = Palette.text
        field.placeholder = placeholder
        field.clearButtonMode = .whileEditing
        field.accessibilityIdentifier = id
        field.heightAnchor.constraint(greaterThanOrEqualToConstant: 30).isActive = true
    }

    /// A row that picks one of several: its title, and a pop-up button that
    /// shows the choice and lists the others.
    private func picker(_ title: String, value: String, id: String, enabled: Bool = true, detail: String? = nil, actions: [UIMenuElement]) -> UIView {
        let button = UIButton(configuration: .plain())
        configurePicker(button, value: value, id: id)
        button.menu = UIMenu(children: actions)
        button.showsMenuAsPrimaryAction = true
        button.isEnabled = enabled
        return pickerRow(title, button: button, detail: detail)
    }

    private func pickerRow(_ title: String, button: UIButton, detail: String? = nil) -> UIView {
        let label = UILabel()
        label.text = title
        label.font = Fonts.ui(.sans, 16)
        label.textColor = Palette.text
        label.setContentCompressionResistancePriority(.required, for: .horizontal)
        let row = UIStackView(arrangedSubviews: [label, button])
        row.alignment = .center
        row.spacing = 12
        button.setContentHuggingPriority(.defaultLow, for: .horizontal)
        button.contentHorizontalAlignment = .trailing
        let stack = UIStackView(arrangedSubviews: [row] + (detail.map { [note($0)] } ?? []))
        stack.axis = .vertical
        stack.spacing = 2
        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0)
        return stack
    }

    private func configurePicker(_ button: UIButton, value: String, id: String) {
        var c = UIButton.Configuration.plain()
        c.title = value
        c.image = UIImage(systemName: "chevron.up.chevron.down", withConfiguration: UIImage.SymbolConfiguration(pointSize: 12, weight: .medium))
        c.imagePlacement = .trailing
        c.imagePadding = 6
        c.baseForegroundColor = Palette.secondary
        c.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0)
        c.titleLineBreakMode = .byTruncatingTail
        c.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { a in
            var a = a
            a.font = Fonts.ui(.sans, 16)
            return a
        }
        button.configuration = c
        button.accessibilityIdentifier = id
    }

    private func toggle(_ title: String, detail: String?, on: Bool, id: String, enabled: Bool = true, changed: @escaping (Bool) -> Void) -> UIView {
        let label = UILabel()
        label.text = title
        label.font = Fonts.ui(.sans, 16)
        label.textColor = enabled ? Palette.text : Palette.tertiary
        label.numberOfLines = 0
        let text = UIStackView(arrangedSubviews: [label] + (detail.map { [note($0, tone: enabled ? Palette.secondary : Palette.tertiary)] } ?? []))
        text.axis = .vertical
        text.spacing = 2
        let control = UISwitch()
        control.isOn = on
        control.isEnabled = enabled
        control.onTintColor = Palette.accent
        control.accessibilityIdentifier = id
        control.accessibilityLabel = title
        control.addAction(UIAction { [weak control] _ in changed(control?.isOn ?? false) }, for: .valueChanged)
        control.setContentHuggingPriority(.required, for: .horizontal)
        let row = UIStackView(arrangedSubviews: [text, control])
        row.alignment = .center
        row.spacing = 12
        row.isLayoutMarginsRelativeArrangement = true
        row.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 10, leading: 0, bottom: 10, trailing: 0)
        return row
    }

    /// Who it is: built once, so typing is never interrupted by what loads.
    private func buildIdentity() {
        styleField(nameField, placeholder: "Ada", id: "agent-edit-name")
        nameField.text = form.name
        nameField.autocapitalizationType = .words
        nameField.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            self.form.name = self.nameField.text ?? ""
            if self.unnamed, !self.form.trimmedName.isEmpty {
                self.unnamed = false
                self.nameError.isHidden = true
            }
        }, for: .editingChanged)
        nameError.text = "Give it a name."
        nameError.font = Fonts.ui(.sans, 13)
        nameError.textColor = Palette.danger
        nameError.isHidden = true
        nameError.accessibilityIdentifier = "agent-edit-name-error"

        styleField(roleField, placeholder: "Research, inbox, releases…", id: "agent-edit-role")
        roleField.text = form.role
        roleField.addAction(UIAction { [weak self] _ in self?.form.role = self?.roleField.text ?? "" }, for: .editingChanged)

        styleField(emojiField, placeholder: "One emoji", id: "agent-edit-emoji")
        emojiField.text = form.emoji
        emojiField.autocorrectionType = .no
        emojiField.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            // One emoji: the one typed last.
            let typed = (self.emojiField.text ?? "").trimmingCharacters(in: .whitespaces)
            let one = typed.last.map(String.init) ?? ""
            if one != self.emojiField.text { self.emojiField.text = one }
            self.form.emoji = one
        }, for: .editingChanged)

        syncGroup()

        instructionsView.font = Fonts.ui(.sans, 16)
        instructionsView.textColor = Palette.text
        instructionsView.backgroundColor = .clear
        instructionsView.isScrollEnabled = false
        instructionsView.textContainerInset = UIEdgeInsets(top: 4, left: 0, bottom: 4, right: 0)
        instructionsView.textContainer.lineFragmentPadding = 0
        instructionsView.text = form.instructions
        instructionsView.delegate = self
        instructionsView.accessibilityIdentifier = "agent-edit-instructions"
        instructionsView.heightAnchor.constraint(greaterThanOrEqualToConstant: 120).isActive = true
        instructionsPlaceholder.text = "Who it is and how it should work."
        instructionsPlaceholder.font = Fonts.ui(.sans, 16)
        instructionsPlaceholder.textColor = Palette.tertiary
        instructionsPlaceholder.translatesAutoresizingMaskIntoConstraints = false
        instructionsView.addSubview(instructionsPlaceholder)
        NSLayoutConstraint.activate([
            instructionsPlaceholder.topAnchor.constraint(equalTo: instructionsView.topAnchor, constant: 4),
            instructionsPlaceholder.leadingAnchor.constraint(equalTo: instructionsView.leadingAnchor),
        ])
        counter.font = Fonts.ui(.sans, 12).withMonospacedDigits()
        counter.textAlignment = .right
        counter.accessibilityIdentifier = "agent-edit-instructions-count"
        syncInstructions()

        content.addArrangedSubview(card([
            labeled("Name", nameField, below: [nameError]),
            labeled("Role", roleField),
            labeled("Emoji", emojiField),
            // Kept and changed in place, like the fields above it.
            pickerRow("Group", button: groupButton),
        ]))
        content.addArrangedSubview(header("Instructions"))
        let instructions = UIStackView(arrangedSubviews: [instructionsView, counter])
        instructions.axis = .vertical
        instructions.spacing = 4
        instructions.isLayoutMarginsRelativeArrangement = true
        instructions.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 10, leading: 0, bottom: 10, trailing: 0)
        content.addArrangedSubview(card([instructions]))
        content.addArrangedSubview(note("Longer knowledge belongs in files in its folder.").padded())
    }

    private func syncGroup() {
        let groups = app.agents?.groups ?? []
        // An agent whose group is gone is in none.
        if let id = form.groupId, !groups.contains(where: { $0.id == id }) { form.groupId = nil }
        let shown = groups.first { $0.id == form.groupId }?.name ?? "No group"
        configurePicker(groupButton, value: shown, id: "agent-edit-group")
        var actions: [UIMenuElement] = [UIAction(title: "No group", state: form.groupId == nil ? .on : .off) { [weak self] _ in
            self?.form.groupId = nil
            self?.syncGroup()
        }]
        actions += groups.map { group in
            UIAction(title: group.name, state: group.id == form.groupId ? .on : .off) { [weak self] _ in
                self?.form.groupId = group.id
                self?.syncGroup()
            }
        }
        groupButton.menu = UIMenu(children: actions)
        groupButton.showsMenuAsPrimaryAction = true
        groupButton.setContentHuggingPriority(.defaultLow, for: .horizontal)
        groupButton.contentHorizontalAlignment = .trailing
    }

    func textViewDidChange(_ textView: UITextView) {
        form.instructions = textView.text
        syncInstructions()
    }

    private func syncInstructions() {
        instructionsPlaceholder.isHidden = !form.instructions.isEmpty
        counter.text = AgentEdits.counter(form.instructions)
        counter.textColor = AgentEdits.units(form.instructions) > AgentEdits.maxInstructions ? Palette.danger : Palette.tertiary
    }

    // MARK: What changes with what is picked or loaded

    private func homeName(_ id: String?) -> String {
        guard let id else { return "the computer Wavex picks" }
        return homes.first { $0.deviceId == id }?.name ?? app.deviceName(id)
    }

    private func homeOnline(_ id: String) -> Bool {
        homes.first { $0.deviceId == id }?.online ?? app.hostOptions.first { $0.id == id }?.online ?? false
    }

    private var home: AgentHome? { homes.first { $0.deviceId == form.homeDeviceId } }

    private func checkCloud(force: Bool = false) {
        guard owner === app.client else {
            cloudTurn += 1
            offer = nil
            dismiss(animated: false)
            return
        }
        let previous = homes
        homes = app.agentHomes()
        let device = form.homeDeviceId.flatMap { app.cloudHomeReady($0) ? $0 : nil }
        guard force || checkingHome != device else {
            if previous != homes { rebuild() }
            return
        }
        checkingHome = device
        offer = nil
        refusal = nil
        cloudTurn += 1
        let turn = cloudTurn
        rebuild()
        guard making || form.place == .cloud, let device, let owner else { return }
        Task { @MainActor [weak self] in
            do {
                let result = try await owner.cloudAgentOffer(home: device)
                guard let self, turn == cloudTurn, owner === app.client, result.home == form.homeDeviceId,
                      app.cloudHomeReady(device) else { return }
                offer = result
                rebuild()
            } catch {
                guard let self, turn == cloudTurn, owner === app.client else { return }
                refusal = AgentEdits.problem(error)
                rebuild()
            }
        }
    }

    private var cloudIssue: String? {
        guard let id = form.homeDeviceId else { return "Choose a personal home computer." }
        guard homeOnline(id) else { return "The home computer is offline. Reconnect it to manage the Cloud machine." }
        guard owner === app.client, app.cloudHomeReady(id) else { return "Connect or update Wavex on the home computer." }
        guard let offer, offer.home == id else { return refusal ?? "Checking Cloud…" }
        return nil
    }

    private var picked: CloudAgentModel? {
        offer?.models.first { $0.harness == form.harness && $0.id == form.model }
    }

    private var validCloud: Bool { cloudIssue == nil && form.canSaveCloud(offer) }

    private func rebuild() {
        navigationItem.rightBarButtonItem?.isEnabled = !busy && (form.place != .cloud || validCloud)
        dynamic.arrangedSubviews.forEach { $0.removeFromSuperview() }
        dynamic.addArrangedSubview(header("Runs on"))
        dynamic.addArrangedSubview(whereCard())
        if making, form.place == .sandbox || form.place == .host {
            let what = form.place == .sandbox
                ? "In a machine of its own on \(homeName(form.homeDeviceId)), with its folder shared in."
                : "In its folder on \(homeName(form.homeDeviceId)), with what that computer has."
            dynamic.addArrangedSubview(note(what).padded())
        } else if !making {
            dynamic.addArrangedSubview(note(AgentEdits.whereFixed).padded())
        }
        if refusal != nil {
            dynamic.addArrangedSubview(UIButton(configuration: .plain(), primaryAction: UIAction(title: "Check Cloud again") { [weak self] _ in
                self?.checkCloud(force: true)
            }))
        }
        dynamic.addArrangedSubview(header("Model for new chats"))
        if form.place == .cloud {
            dynamic.addArrangedSubview(card(cloudModelRows()))
            let details = [making ? AgentEdits.cloudCreate : nil, offer?.cost, AgentEdits.cloudNote].compactMap { $0 }
            let message = cloudIssue ?? (validCloud ? details.joined(separator: " ") : "Choose a model available in Cloud.")
            dynamic.addArrangedSubview(note(message, id: "agent-edit-cloud-note").padded())
        } else {
            dynamic.addArrangedSubview(card(modelRows()))
            dynamic.addArrangedSubview(note(catalogNote() ?? "Tasks handed to it from now on start with this. Chats it already has keep theirs.", id: "agent-edit-model-note").padded())
        }

        var c = UIButton.Configuration.plain()
        c.title = more ? "Fewer options" : "More options"
        c.baseForegroundColor = Palette.accent
        c.contentInsets = NSDirectionalEdgeInsets(top: 12, leading: 16, bottom: 4, trailing: 16)
        let toggleMore = UIButton(configuration: c, primaryAction: UIAction { [weak self] _ in
            guard let self else { return }
            self.more.toggle()
            if self.more { self.loadServers() }
            self.rebuild()
        })
        toggleMore.contentHorizontalAlignment = .leading
        toggleMore.accessibilityIdentifier = "agent-edit-more"
        dynamic.addArrangedSubview(toggleMore)
        if more { addMore() }
    }

    private func whereCard() -> UIView {
        guard making else {
            let label = UILabel()
            label.text = "\(homeName(form.homeDeviceId)) · \(AgentEdits.placeLabel(form.place))"
            label.font = Fonts.ui(.sans, 16)
            label.textColor = Palette.text
            label.numberOfLines = 0
            label.accessibilityIdentifier = "agent-edit-where"
            return card([labeled("Runs on", label)])
        }
        var devices: [UIMenuElement] = [UIAction(title: AgentEdits.letWavexPick, state: form.homeDeviceId == nil ? .on : .off) { [weak self] _ in
            self?.pickHome(nil)
        }]
        for h in homes {
            let state = [h.online ? "Online" : "Offline", h.isDefault ? "Default" : nil].compactMap { $0 }.joined(separator: " · ")
            devices.append(UIAction(
                title: h.name,
                subtitle: h.runsAgents ? state : "Its Wavex doesn't run agents yet",
                attributes: h.runsAgents ? [] : .disabled,
                state: h.deviceId == form.homeDeviceId ? .on : .off
            ) { [weak self] _ in self?.pickHome(h.deviceId) })
        }
        let shownHome = form.homeDeviceId.map { homeName($0) } ?? AgentEdits.letWavexPick
        var places: [UIMenuElement] = [UIAction(title: AgentEdits.placeLabel(.host), state: form.place == .host ? .on : .off) { [weak self] _ in
            self?.pickPlace(.host)
        }]
        if home?.runsSandboxes == true {
            places.append(UIAction(title: AgentEdits.placeLabel(.sandbox), state: form.place == .sandbox ? .on : .off) { [weak self] _ in
                self?.pickPlace(.sandbox)
            })
        }
        places.append(UIAction(title: AgentEdits.placeLabel(.cloud), subtitle: cloudIssue ?? AgentEdits.cloudCreate,
                               attributes: cloudIssue == nil ? [] : .disabled, state: form.place == .cloud ? .on : .off) { [weak self] _ in
            self?.pickPlace(.cloud)
        })
        return card([
            picker("Runs on", value: shownHome, id: "agent-edit-device", enabled: !attempted, actions: devices),
            picker("Where it works", value: AgentEdits.placeLabel(form.place), id: "agent-edit-place", enabled: !attempted, actions: places),
        ])
    }

    private func pickPlace(_ place: AgentPlace) {
        guard !attempted, place != .cloud || cloudIssue == nil else { return }
        form.place = place
        loadCatalog()
        if more { loadServers() }
        rebuild()
    }

    private func pickHome(_ id: String?) {
        guard !attempted, id != form.homeDeviceId else { return }
        form.homeDeviceId = id
        checkCloud(force: true)
        if form.place == .sandbox, home?.runsSandboxes != true { form.place = .host }
        // What one computer offers says nothing of another's.
        form.harness = nil
        form.model = nil
        form.reasoning = nil
        form.access = nil
        servers = .idle
        if !form.allServers { form.servers = [] }
        loadCatalog()
        if more { loadServers() }
        rebuild()
    }

    /// The device whose catalog and servers the editor shows: where it lives.
    private var catalogDevice: String? { form.place == .cloud ? nil : form.homeDeviceId }

    private func cloudModelRows() -> [UIView] {
        var choices: [UIMenuElement] = [UIAction(title: "Cloud default", state: form.harness == nil ? .on : .off) { [weak self] _ in
            self?.pickHarness(nil)
        }]
        for model in offer?.models ?? [] {
            choices.append(UIAction(title: model.label, subtitle: model.harness, state: picked == model ? .on : .off) { [weak self] _ in
                self?.form.harness = model.harness
                self?.form.model = model.id
                self?.form.reasoning = nil
                self?.rebuild()
            })
        }
        let levels = picked?.reasoningLevels ?? []
        let options: [String?] = [nil] + levels.map { Optional($0) }
        let reasoning: [UIMenuElement] = options.map { level in
            UIAction(title: level.map(AgentEdits.titled) ?? "Default", state: form.reasoning == level ? .on : .off) { [weak self] _ in
                self?.form.reasoning = level
                self?.rebuild()
            }
        }
        return [
            picker("Model", value: picked?.label ?? form.model ?? "Cloud default", id: "agent-edit-model", enabled: offer != nil, actions: choices),
            picker("Reasoning", value: form.reasoning.map(AgentEdits.titled) ?? "Default", id: "agent-edit-reasoning", enabled: !levels.isEmpty, actions: reasoning),
        ]
    }

    private func loadCatalog() {
        catalogTurn += 1
        let turn = catalogTurn
        models = .idle
        guard let device = catalogDevice, homeOnline(device) else {
            harnesses = .idle
            return
        }
        harnesses = .loading
        Task { @MainActor [weak self] in
            guard let self else { return }
            let list = await self.app.harnesses(on: device)
            guard turn == self.catalogTurn else { return }
            self.harnesses = .loaded(list)
            self.rebuild()
            self.loadModels()
        }
    }

    private func loadModels() {
        let turn = catalogTurn
        guard let device = catalogDevice, let harness = form.harness, case .loaded = harnesses else {
            models = .idle
            return
        }
        models = .loading
        Task { @MainActor [weak self] in
            guard let self else { return }
            let list = await self.app.models(on: device, harness: harness)
            guard turn == self.catalogTurn, harness == self.form.harness else { return }
            self.models = .loaded(list)
            self.rebuild()
        }
    }

    /// Why the model can't be picked here, when it can't.
    private func catalogNote() -> String? {
        guard let device = catalogDevice else {
            return "Pick the computer it runs on to choose a model. Until then new chats use that computer's default."
        }
        let name = homeName(device)
        switch harnesses {
        case .idle: return homeOnline(device) ? nil : "\(name) is offline, so its models can't be listed. New chats use its default."
        case .loading: return "Asking \(name) for its models…"
        case let .failed(why): return why
        case let .loaded(list): return list.isEmpty ? "\(name) didn't list any models. New chats use its default." : nil
        }
    }

    private func modelRows() -> [UIView] {
        var listedHarnesses: [HarnessInfo] = []
        if case let .loaded(list) = harnesses { listedHarnesses = list }
        var listedModels: [ModelInfo] = []
        if case let .loaded(list) = models { listedModels = list }
        let canPick = !listedHarnesses.isEmpty

        var harnessActions: [UIMenuElement] = [UIAction(title: AgentEdits.deviceDefault, state: form.harness == nil ? .on : .off) { [weak self] _ in
            self?.pickHarness(nil)
        }]
        harnessActions += listedHarnesses.map { h in
            UIAction(title: h.label, state: h.id == form.harness ? .on : .off) { [weak self] _ in self?.pickHarness(h.id) }
        }
        let harnessShown = form.harness.map { id in listedHarnesses.first { $0.id == id }?.label ?? HarnessNames.label(id) } ?? AgentEdits.deviceDefault

        var modelActions: [UIMenuElement] = [UIAction(title: AgentEdits.deviceDefault, state: form.model == nil ? .on : .off) { [weak self] _ in
            self?.form.model = nil
            self?.form.reasoning = nil
            self?.rebuild()
        }]
        modelActions += listedModels.map { m in
            UIAction(title: m.label, subtitle: m.description, state: m.id == form.model ? .on : .off) { [weak self] _ in
                guard let self else { return }
                self.form.model = m.id
                if let r = self.form.reasoning, !m.reasoningLevels.contains(r) { self.form.reasoning = nil }
                self.rebuild()
            }
        }
        let modelShown = form.model.map { id in listedModels.first { $0.id == id }?.label ?? id } ?? AgentEdits.deviceDefault

        let levels = listedModels.first { $0.id == form.model }?.reasoningLevels
            ?? listedHarnesses.first { $0.id == form.harness }?.reasoningLevels ?? []
        var reasoningActions: [UIMenuElement] = [UIAction(title: AgentEdits.deviceDefault, state: form.reasoning == nil ? .on : .off) { [weak self] _ in
            self?.form.reasoning = nil
            self?.rebuild()
        }]
        reasoningActions += levels.map { level in
            UIAction(title: AgentEdits.titled(level), state: level == form.reasoning ? .on : .off) { [weak self] _ in
                self?.form.reasoning = level
                self?.rebuild()
            }
        }
        let reasoningShown = form.reasoning.map(AgentEdits.titled) ?? AgentEdits.deviceDefault

        return [
            picker("Harness", value: harnessShown, id: "agent-edit-harness", enabled: canPick, actions: harnessActions),
            picker("Model", value: modelShown, id: "agent-edit-model", enabled: canPick && form.harness != nil, actions: modelActions),
            picker("Reasoning", value: reasoningShown, id: "agent-edit-reasoning", enabled: canPick && form.harness != nil && !levels.isEmpty, actions: reasoningActions),
        ]
    }

    private func pickHarness(_ id: String?) {
        guard id != form.harness else { return }
        form.harness = id
        form.model = nil
        form.reasoning = nil
        if id == nil { form.access = nil }
        loadModels()
        rebuild()
    }

    // MARK: More options

    private func addMore() {
        // What it may do unasked is kept with the harness, so there is none
        // to set until one is chosen.
        var accessActions: [UIMenuElement] = [UIAction(title: AgentEdits.deviceDefault, state: form.access == nil ? .on : .off) { [weak self] _ in
            self?.form.access = nil
            self?.rebuild()
        }]
        // Only the levels the chosen harness honours, when its computer says.
        var chosen: HarnessInfo?
        if case let .loaded(list) = harnesses, let id = form.harness { chosen = list.first { $0.id == id } }
        accessActions += AgentEdits.offeredAccess(for: chosen).map { mode in
            UIAction(title: mode.1, subtitle: mode.2, state: form.access == mode.0 ? .on : .off) { [weak self] _ in
                self?.form.access = mode.0
                self?.rebuild()
            }
        }
        dynamic.addArrangedSubview(header("May do without asking"))
        dynamic.addArrangedSubview(card([
            picker("Access", value: AgentEdits.accessLabel(form.access), id: "agent-edit-access", enabled: form.harness != nil, actions: accessActions),
        ]))
        dynamic.addArrangedSubview(note(form.harness == nil ? "Choose a model to set this." : "Applies to chats it starts from now on.").padded())

        let styles = app.voice.styles
        var voiceActions: [UIMenuElement] = [UIAction(title: "Default", state: form.voice == nil ? .on : .off) { [weak self] _ in
            self?.form.voice = nil
            self?.rebuild()
        }]
        // One it has that isn't offered here stays its own until another is picked.
        let listed = styles + (form.voice.map { styles.contains($0) ? [] : [$0] } ?? [])
        voiceActions += listed.map { style in
            UIAction(title: AgentEdits.titled(style), state: style == form.voice ? .on : .off) { [weak self] _ in
                self?.form.voice = style
                self?.rebuild()
            }
        }
        dynamic.addArrangedSubview(header("Voice"))
        dynamic.addArrangedSubview(card([
            picker("Voice", value: form.voice.map(AgentEdits.titled) ?? "Default", id: "agent-edit-voice", actions: voiceActions),
        ]))
        dynamic.addArrangedSubview(note("The voice it speaks with on a call. Default is the one from Settings.").padded())

        dynamic.addArrangedSubview(header("Chief"))
        dynamic.addArrangedSubview(card([
            toggle("Chief", detail: "The chief can create agents and hand tasks to any of them. There is one: making this agent the chief unmakes the other.", on: form.chief, id: "agent-edit-chief") { [weak self] on in
                self?.form.chief = on
            },
        ]))

        guard form.place != .cloud else { return }
        dynamic.addArrangedSubview(header("Apps it may use"))
        dynamic.addArrangedSubview(card(appRows()))
        // An app that isn't connected is connected on the Integrations page.
        if let view = integrations, view.known, view.available, view.apps.contains(where: { $0.state != .connected }) {
            var look = UIButton.Configuration.plain()
            look.title = "Connect apps"
            look.image = UIImage(systemName: "link")
            look.imagePadding = 6
            look.baseForegroundColor = Palette.accent
            let connect = UIButton(configuration: look, primaryAction: UIAction { [weak self] _ in
                guard let self else { return }
                self.leftForIntegrations = true
                self.navigationController?.pushViewController(IntegrationsViewController(app: self.app), animated: true)
            })
            connect.contentHorizontalAlignment = .leading
            connect.accessibilityIdentifier = "agent-edit-connect-apps"
            dynamic.addArrangedSubview(connect.padded(vertical: 0))
        }
        var appNotes = ["It reads there on its own. Anything that changes something asks you first."]
        if form.place == .sandbox {
            appNotes.append("Connected accounts don't work in a sandbox yet: an agent running there can't reach them. What you allow here applies once they do.")
        }
        dynamic.addArrangedSubview(note(appNotes.joined(separator: "\n\n")).padded())

        dynamic.addArrangedSubview(header("MCP servers it may use"))
        dynamic.addArrangedSubview(card(serverRows()))
    }

    private func appRows() -> [UIView] {
        guard let view = integrations, view.known else { return [note("Loading apps…").padded(vertical: 12)] }
        guard view.available, !view.apps.isEmpty else {
            return [note(view.error.map(AgentEdits.sentence) ?? "There are no apps to connect here.").padded(vertical: 12)]
        }
        return view.apps.map { app in
            let connected = app.state == .connected
            return toggle(app.name, detail: connected ? nil : "Not connected", on: form.apps.contains(app.id), id: "agent-edit-app-\(app.id)", enabled: connected) { [weak self] on in
                guard let self else { return }
                self.form.apps.removeAll { $0 == app.id }
                if on { self.form.apps.append(app.id) }
            }
        }
    }

    private func loadServers() {
        guard let device = catalogDevice else {
            // A load still on its way for the computer picked before is
            // for no computer shown now.
            serversTurn += 1
            servers = .idle
            return
        }
        if case .loaded = servers { return }
        serversTurn += 1
        let turn = serversTurn
        servers = .loading
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let list = try await self.app.listMcpServers(deviceId: device)
                guard turn == self.serversTurn else { return }
                self.servers = .loaded(list)
            } catch {
                guard turn == self.serversTurn else { return }
                self.servers = .failed(AgentEdits.problem(error))
            }
            self.rebuild()
        }
    }

    private func serverRows() -> [UIView] {
        var listed: [McpServerInfo]?
        var why: String?
        let name = homeName(catalogDevice)
        switch servers {
        case .idle: why = catalogDevice == nil ? "Pick the computer it runs on to name its servers." : nil
        case .loading: why = "Asking \(name) for its servers…"
        case let .failed(problem): why = problem
        case let .loaded(list):
            listed = list
            if list.isEmpty { why = "\(name) has no MCP servers." }
        }
        // Naming servers takes the list of them: without it the agent keeps
        // what it has.
        var rows: [UIView] = [
            toggle("All enabled servers", detail: "Turn this off to name the servers its chats may use.", on: form.allServers, id: "agent-edit-all-servers", enabled: listed != nil || !form.allServers) { [weak self] on in
                self?.form.allServers = on
                self?.rebuild()
            },
        ]
        if !form.allServers {
            for server in listed ?? [] {
                rows.append(toggle(server.name, detail: server.enabled ? server.accountLabel : "Turned off on \(name).", on: form.servers.contains(server.id), id: "agent-edit-server-\(server.id)") { [weak self] on in
                    guard let self else { return }
                    self.form.servers.removeAll { $0 == server.id }
                    if on { self.form.servers.append(server.id) }
                })
            }
        }
        if let why { rows.append(note(why, id: "agent-edit-servers-note").padded(vertical: 12)) }
        return rows
    }

    // MARK: Saving

    private func save(confirmed: CloudAgentOffer? = nil) {
        guard !busy, owner === app.client else { return }
        view.endEditing(true)
        form.name = nameField.text ?? form.name
        form.role = roleField.text ?? form.role
        form.instructions = instructionsView.text
        guard !form.trimmedName.isEmpty else {
            unnamed = true
            nameError.isHidden = false
            scroll.setContentOffset(.zero, animated: true)
            return
        }
        if form.place == .cloud {
            guard validCloud, let offer else { return }
            if making && confirmed == nil {
                let turn = cloudTurn
                let alert = UIAlertController(title: "Create a Cloud agent?",
                    message: [AgentEdits.cloudCreate, offer.cost, AgentEdits.cloudNote].joined(separator: "\n\n"), preferredStyle: .alert)
                alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
                alert.addAction(UIAlertAction(title: "Create agent", style: .default) { [weak self] _ in
                    guard let self, turn == cloudTurn, offer == self.offer else { return }
                    save(confirmed: offer)
                })
                present(alert, animated: true)
                return
            }
        }
        busy = true
        var appsListed: [String]?
        if let view = integrations, view.known, view.available { appsListed = view.apps.map(\.id) }
        var serversListed: [String]?
        if case let .loaded(list) = servers { serversListed = list.map(\.id) }
        let draft = form.draft(making: making, appsListed: appsListed, serversListed: serversListed)
        if form.place == .cloud, let owner, let home = form.homeDeviceId {
            attempted = true
            let turn = cloudTurn
            rebuild()
            Task { @MainActor [weak self] in
                guard let self else { return }
                defer { busy = false; rebuild() }
                guard owner === app.client, turn == cloudTurn, app.cloudHomeReady(home) else { return }
                do {
                    let id = try await owner.saveCloudAgent(agentId: agentId ?? creationId, draft: draft,
                                                            creating: making, confirmedCost: confirmed?.cost)
                    guard owner === app.client, turn == cloudTurn, home == form.homeDeviceId, app.cloudHomeReady(home) else { return }
                    let saved = onSaved
                    dismiss(animated: true) { saved(id) }
                } catch {
                    guard owner === app.client, turn == cloudTurn else { return }
                    problemLabel.text = "Couldn't confirm the save. " + AgentEdits.problem(error)
                    problemLabel.isHidden = false
                    scroll.setContentOffset(.zero, animated: true)
                    checkCloud(force: true)
                }
            }
            return
        }
        do {
            let id = try app.saveAgent(agentId, draft)
            busy = false
            let saved = onSaved
            dismiss(animated: true) { saved(id) }
        } catch {
            NSLog("save agent failed: \(error)")
            busy = false
            // Said at the form, with everything as the person left it.
            problem = "Couldn't save the agent: " + AgentEdits.problem(error)
            problemLabel.text = problem
            problemLabel.isHidden = false
            scroll.setContentOffset(.zero, animated: true)
        }
    }
}

private extension UIView {
    /// The view inset as a note under a card is.
    func padded(vertical: CGFloat = 4) -> UIView {
        let holder = UIView()
        translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(self)
        NSLayoutConstraint.activate([
            topAnchor.constraint(equalTo: holder.topAnchor, constant: vertical),
            bottomAnchor.constraint(equalTo: holder.bottomAnchor, constant: -vertical),
            leadingAnchor.constraint(equalTo: holder.leadingAnchor, constant: 16),
            trailingAnchor.constraint(equalTo: holder.trailingAnchor, constant: -16),
        ])
        return holder
    }
}
