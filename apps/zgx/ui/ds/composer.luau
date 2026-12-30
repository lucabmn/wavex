local Button = require("@self/button")
local Icon = require("@self/icon")
local control = require("@self/control")
local FadeText = require("@self/fade_text")
local Tile = require("@self/tile")
local Dropdown = require("@self/dropdown")
local ModelPicker = require("@self/model_picker")
local Switch = require("@self/switch")
local Menu = require("@self/menu")
local IconButton = require("@self/icon_button").IconButton
local status = require("@self/status")
local markdown = require("@self/markdown_edit")
local material = require("@self/material")
local DropOverlay = require("@self/drop_overlay")
local cargo = require("@self/composer_cargo")
local Lightbox = require("@self/lightbox")
local dock = require("@self/composer_dock")
local ask = require("@self/composer_ask")
local mentions = require("@self/composer_mentions")
local locale = require("@self/locale")
local Tooltip = require("@self/tooltip")
local context_usage = require("@self/context_usage")
local TextMetrics = require("@self/composer_metrics")
local Draft = require("@self/draft_text")
local Layout = require("@self/composer_layout")
local ComposerMotion = require("@self/composer_motion")
local EditorMenu = require("@self/editor_menu")
local ComposerAtoms = require("@self/composer_atoms")

type ViewGeometry = {
	height: number, header_height: number, tray_inset: number,
	text: { left: number, right: number, top: number, height: number },
	controls: Layout.Controls,
}

export type Usage = context_usage.Usage

export type Device = {
	value: string,
	label: string,
	-- What the chip says, where the list's label is too long for it.
	short: string?,
	cloud: boolean?,
	box: boolean?,
	you: boolean?,
	offline: boolean?,
	description: string?,
	disabled: boolean?,
	-- It can't be used as things stand: choosing it calls `on_fix_device`.
	fix: boolean?,
}
export type Notice = {
	tone: ("neutral" | "info" | "success" | "warning" | "danger")?,
	text: string,
	spinner: boolean?,
	action: string?,
	dismissable: boolean?,
	quiet: boolean?,
}
export type Answer = { values: { string }, text: string }
-- What keeps the chat's place from answering, or what it's busy with: one line over the words, always in sight, where a notice folds into the dock's pill.
export type Banner = {
	text: string,
	detail: string?,
	tone: ("neutral" | "warning" | "danger")?,
	spinner: boolean?,
	action: string?,
	dismissable: boolean?,
}
export type Fixed = {
	device: string?,
	name: string?,
	worktree: boolean,
	project: string?,
	hue: string?,
	src: string?,
	emoji: string?,
	cloud: boolean?,
	box: boolean?,
	reach: string?,
}
export type Sizes = { rest: number, target: number, presented: number, active: boolean, ready: boolean, settling: boolean, context: number }
export type Props = {
	on_sizes: ((sizes: Sizes) -> ())?,
	value: State<string>,
	placeholder: (string | Message)?,
	send_with: (() -> string)?,
	keep: string?,
	expanded: (boolean | () -> boolean)?,
	snap: State<number>?,
	running: State<boolean>?,
	access: State<string?>?,
	access_auto: (() -> boolean)?,
	plan: State<boolean>?,
	model: State<string?>,
	effort: State<string?>,
	fast: State<boolean>?,
	options: State<{ [string]: string }>?,
	harnesses: { ModelPicker.Harness } | State<{ ModelPicker.Harness }> | () -> { ModelPicker.Harness },
	models: { ModelPicker.Model } | State<{ ModelPicker.Model }> | () -> { ModelPicker.Model },
	models_loading: (() -> boolean)?,
	models_refreshing: ((harness: string) -> boolean)?,
	model_label: (() -> string?)?,
	default_model: (() -> string?)?,
	accounts: ((harness: string, model: string, provider: string?) -> { ModelPicker.Account }?)?,
	account_group: ((harness: string, provider: string?) -> ModelPicker.AccountGroup?)?,
	on_account: ((harness: string, id: string) -> ())?,
	on_accounts_open: (() -> ())?,
	context: (number | () -> number)?,
	usage: (() -> Usage?)?,
	over_art: (() -> boolean)?,
	device: State<string?>?,
	devices: ({ Device } | State<{ Device }> | () -> { Device })?,
	checkout: State<string?>?,
	-- Whether a new Box takes the uncommitted changes along, and whether there is anything to take.
	carry: State<boolean>?,
	can_carry: (() -> boolean)?,
	on_fix_device: ((value: string) -> ())?,
	branch: State<string?>?,
	branches: ({ Dropdown.Item } | State<{ Dropdown.Item }> | () -> { Dropdown.Item })?,
	branches_empty: ((query: string) -> Dropdown.Empty)?,
	branch_fixed: (() -> Fixed?)?,
	on_reach: ((reach: string) -> ())?,
	-- Ways on from where a session works, under its "Work in" (moving the chat to another device).
	place_actions: { Dropdown.Action }?,
	reach: State<string?>?,
	reach_default: (() -> string?)?,
	-- Answers false when nothing was sent: the words then stay where they are.
	on_send: ((text: string, aside: boolean?, how: string?) -> ...any)?,
	-- While the agent works: which way a key event sends, if it is one of the ways' keys ("queue", "steer", "interrupt"); the way the send key and button take; the keys of each, to show them; and the template that has Enter steer.
	send_how: ((e: any) -> string?)?,
	send_default: (() -> string)?,
	send_keys: (() -> { [string]: string })?,
	enter_steers: (() -> boolean)?,
	on_enter_steers: ((on: boolean) -> ())?,
	-- Whether a send can go out "aside" right now: the message leaves, the composer stays where it is for the next one (a new chat started without opening it).
	-- While it can, ⌘↩ sends aside (⌘⇧↩ where ⌘↩ is the send key) and `on_send` is told so.
	send_aside: (() -> boolean)?,
	-- ↑ (-1) and ↓ (1) in the field, when nothing else takes them: true when the owner showed an earlier prompt, so the caret stays where it is.
	on_history: ((dir: number) -> boolean)?,
	on_stop: (() -> ())?,
	on_escape: (() -> boolean)?,
	on_attach: (() -> ())?,
	-- More under the plus than files (a goal, say): a menu with "Attach files…" first and these after it. With none, the plus opens the file picker as before.
	plus_items: (() -> { { label: string, icon: string?, on_select: () -> () } })?,
	-- Words only, while it says so: nothing is attached, pasted in or dropped on it, and nothing of the run is chosen. The add button, the access and branch chips and the model picker stay away. For a chat that runs where none of them is this computer's to say (one with a team's agent).
	plain: (() -> boolean)?,
	menus_below: (boolean | () -> boolean)?,
	project: State<string?>?,
	projects: ({ Project } | State<{ Project }> | () -> { Project })?,
	on_new_project: (() -> ())?,

	cargo: State<{ cargo.Item }>?,
	on_remove_cargo: ((id: string) -> ())?,
	on_retry_cargo: ((id: string) -> ())?,
	on_open_cargo: ((id: string) -> ())?,
	atoms: State<{ ComposerAtoms.AtomEntry }>?,
	cargo_chip: ((item: cargo.Item) -> ComposerAtoms.ChipSpec?)?,
	on_paste_text: ((text: string) -> boolean)?,
	on_paste_image: (() -> boolean)?,
	on_files: ((files: { any }) -> ())?,
	dropping: State<boolean>?,

	queue: State<{ dock.Queued }>?,
	can_steer: (boolean | () -> boolean)?,
	-- True while `placeholder` must stay as given: a team's chat names whom the words go to, and the field doesn't trade that for the line that Enter queues.
	own_placeholder: (() -> boolean)?,
	turn_running: (() -> boolean)?,
	on_queue_send: ((id: string) -> ())?,
	on_queue_edit: ((id: string) -> ())?,
	on_queue_remove: ((id: string) -> ())?,
	on_queue_reorder: ((from: number, to: number) -> ())?,
	on_queue_save: ((id: string) -> ())?,
	on_queue_cancel: ((id: string) -> ())?,
	todos: State<{ dock.Todo }>?,
	on_dismiss_todos: (() -> ())?,
	tasks: State<{ dock.Task }>?,
	on_stop_task: ((id: string) -> ())?,
	on_stop_all: (() -> ())?,
	on_open_task: ((id: string) -> ())?,
	on_answer_task: ((task: string, answer: string) -> ())?,
	task_detail: ((id: string, row: State<any>) -> Node)?,
	tray: State<dock.Tray?>?,
	alerts: State<{ dock.Alert }>?,
	on_alert_action: ((id: string) -> ())?,
	on_dismiss_alert: ((id: string) -> ())?,
	aside: (() -> number?)?,
	on_pill_width: ((w: number?) -> ())?,

	question: State<ask.Question?>?,
	chosen: State<{ [string]: boolean }>?,
	on_pick: ((value: string) -> ())?,
	on_answer: ((answer: Answer) -> ())?,
	on_back: (() -> ())?,
	on_close_question: (() -> ())?,
	approval: State<ask.Approval?>?,
	on_approve: ((scope: "once" | "always") -> ())?,
	on_deny: (() -> ())?,
	can_always: (boolean | () -> boolean)?,
	-- The card over everything a chat waits on (screens/chat/asks): this one's answer sent at once, every saved one sent, a step to another.
	on_send_now: ((answer: Answer) -> ())?,
	on_send_all: ((answer: Answer) -> ())?,
	on_step: ((by: number, answer: Answer?) -> ())?,
	-- A finished plan to approve, to send back with what should change, or to reject.
	plan_ask: State<ask.Plan?>?,
	-- Keys for what stands over the composer (the limit card), asked first while nothing is typed: true takes the key.
	on_key: ((e: any) -> boolean)?,
	on_plan: ((what: "approve" | "changes" | "reject", text: string?) -> ())?,

	notice: State<Notice?>?,
	on_notice_action: (() -> ())?,
	on_dismiss_notice: (() -> ())?,
	banner: (() -> Banner?)?,
	on_banner: (() -> ())?,
	on_dismiss_banner: (() -> ())?,
	dictating: State<boolean>?,
	on_dictate: (() -> ())?,
	on_cancel_dictation: (() -> ())?,
	dictation: any?,
	disabled: (boolean | () -> boolean)?,
	mentions: any?,
	narrow: (() -> boolean)?,
	focus: State<number>?,
	toolbar_id: string?,
	drop_overlay: boolean?,
	open_model: State<number>?,
	model_open: State<boolean>?,
	-- A row of the screen's own at the model picker's foot (ds/model_picker `after`).
	model_after: (() -> Node)?,
	-- While `model_after` has something to show (the picker's foot stays away otherwise).
	model_after_when: (() -> boolean)?,
	-- Words on the model button in place of the model (ds/model_picker `over`).
	model_over: (() -> string?)?,
	mention_enabled: ((trigger: string) -> boolean)?,
	on_mention: ((item: any, trigger: string, token: string) -> ())?,
	-- Told the mention typed at the caret as it changes (nil once there is none): what to search for it.
	on_mention_token: ((token: any) -> ())?,
	mention_empty: { [string]: string }?,
	draft_key: (() -> any)?,
	mention_sections: { [string]: { { id: string, label: any } } }?,
	-- A mention row's face where it has one (an agent's), 20 points across, as the app draws it.
	mention_face: ((item: any) -> Node?)?,
}

local BRANCH_MIN = 156
local BRANCH_KEEP, PLACE_CHROME = 72, 50
local PROJECT_MIN, PROJECT_MAX, BRANCH_MAX, BRANCH_FLOOR = 44, 140, 180, 36
local DEVICE_MAX, DEVICE_KEEP, DEVICE_MIN = 120, 72, 36
local PLACE_CHEVRON = 14
local CHIP_H, CHIP_RADIUS = 24, "$radius.lg"
local LIFT = "$wavex.space.hair"
type Folded = { level: number, access_at: { [string]: number }, where_icon: number?, model_at: { [string]: number }? }
local FOOTER_GAP = 4
local function head_gap(): number
	local v = ui.theme.get("wavex.composer.chip.below")
	return if type(v) == "number" then v else 12
end
local NARROW = 480
local VOICE_LIMIT, VOICE_WARN = 60, 10

local function read<T>(v: T | () -> T): T
	return if type(v) == "function" then (v :: () -> T)() else v :: T
end

local function worded(t: { [string]: any }, words: { [string]: string }): any
	local out = table.clone(t)
	for field, key in words do
		out[field] = locale.s(key)
	end
	return out
end

local function ACCESS(auto: boolean, chosen: string?): { Dropdown.Item }
	local items = {
		worded({ value = "supervised", icon = "access-supervised" }, {
			label = "ds.composer.access.supervised",
			description = "ds.composer.access.supervised_hint",
		}),
		worded({ value = "edits", icon = "access-edits" }, {
			label = "ds.composer.access.edits",
			description = "ds.composer.access.edits_hint",
		}),
	}
	if auto or chosen == "auto" then
		table.insert(items, worded({ value = "auto", icon = "shield-check", disabled = not auto }, {
			label = if auto then "ds.composer.access.auto" else "ds.composer.access.auto_unavailable",
			description = if auto then "ds.composer.access.auto_hint" else "ds.composer.access.auto_unavailable_hint",
		}))
	end
	table.insert(items, worded({ value = "full", icon = "access-full" }, {
		label = "ds.composer.access.full",
		description = "ds.composer.access.full_hint",
	}))
	return items
end

-- A menu's row that is a switch, with a line under it saying what it does.
local function switch_row(on: State<boolean>, icon: Icon.Name, title: string, hint: string): Node
	local row: ContainerProps = {
		on_click = function()
			on:toggle()
		end,
		Menu.glyph(icon),
		ui.column {
			grow = 1,
			min_w = 0,
			gap = "$wavex.space.hair",
			ui.text {
				locale.t(title :: any),
				text_size = "$font.size.md",
				line_height = "$font.line.md",
				weight = "$font.weight.medium",
				color = "$text.primary",
			},
			ui.text {
				locale.t(hint :: any),
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.tertiary",
				wrap = true,
			},
		},
		ui.div { self = "center", Switch { value = on, label = locale.t(title :: any) :: any } },
	}
	Menu.look(row, true)
	return ui.row(row)
end

local function plan_row(plan: State<boolean>): Node
	return switch_row(plan, "map-arrow-right", "ds.composer.plan.mode", "ds.composer.plan.hint")
end

local function banner_row(banner: () -> Banner?, on_action: (() -> ())?, on_dismiss: (() -> ())?): Node
	local function toned(): string?
		local b = banner()
		return if b and (b.tone == "danger" or b.tone == "warning") then b.tone else nil
	end
	local function line(text: () -> string?, size: string, height: string, color: string): Node
		return ui.show(function(): boolean
			return text() ~= nil
		end, ui.text {
			function(): string
				return text() or ""
			end,
			literal = true,
			wrap = true,
			w_full = true,
			text_size = size,
			line_height = height,
			color = color,
		})
	end
	return ui.show(function(): boolean
		return banner() ~= nil
	end, ui.row {
		id = "composer-banner",
		role = "status",
		w_full = true,
		shrink = 0,
		min_h = 44,
		pl = "$space.4",
		pr = "$wavex.space.snug",
		py = "$space.2",
		gap = "$space.2",
		items = "center",
		relative = true,
		ui.div { absolute = true, left = 0, right = 0, bottom = 0, h = 1, bg = "$border.subtle", aria_hidden = true, pointer_events = "none" },
		ui.show(function(): boolean
			local b = banner()
			return b ~= nil and (b.spinner == true or toned() ~= nil)
		end, ui.div {
			w = 16,
			h = 16,
			shrink = 0,
			items = "center",
			justify = "center",
			ui.show(function(): boolean
				local b = banner()
				return b ~= nil and b.spinner == true
			end, status.StatusIcon { kind = "working", size = 14 }, Icon {
				name = "danger-triangle",
				size = 14,
				color = function(): string
					return `$wavex.tone.{toned() or "warning"}.ink`
				end,
			}),
		}),
		ui.column {
			grow = 1,
			basis = 0,
			min_w = 0,
			line(function(): string?
				local b = banner()
				return b and b.text
			end, "$font.size.sm", "$font.line.sm", "$text.primary"),
			line(function(): string?
				local b = banner()
				return b and b.detail
			end, "$font.size.sm", "$font.line.sm", "$text.tertiary"),
		},
		ui.show(function(): boolean
			local b = banner()
			return on_action ~= nil and b ~= nil and b.action ~= nil
		end, Button {
			ui.text {
				function(): string
					local b = banner()
					return b and b.action or ""
				end,
			},
			size = "sm",
			tone = "secondary",
			rounded = "$radius.full",
			on_click = function()
				if on_action then
					on_action()
				end
			end,
		}),
		ui.show(function(): boolean
			local b = banner()
			return on_dismiss ~= nil and b ~= nil and b.dismissable == true
		end, IconButton {
			icon = "close",
			label = locale.t("ds.composer_dock.dismiss"),
			tooltip = locale.s("ds.composer_dock.dismiss"),
			size = "sm",
			tone = "quiet",
			on_click = function()
				if on_dismiss then
					on_dismiss()
				end
			end,
		}),
	})
end

type Choice = Dropdown.Item

local function CHECKOUTS(): { Choice }
	return {
	worded({ value = "local", icon = "folder" }, {
		label = "ds.composer.checkout.local",
		description = "ds.composer.checkout.local_hint",
	}),
	worded({ value = "worktree", icon = "worktree" }, {
		label = "ds.composer.checkout.worktree",
		description = "ds.composer.checkout.worktree_hint",
	}),
	}
end

local function REACHES(): { Choice }
	return {
	worded({ value = "devices", icon = "monitor" }, {
		label = "ds.composer.reach.devices",
		description = "ds.composer.reach.devices_permission",
	}),
	worded({ value = "isolated", icon = "shield-check" }, {
		label = "ds.composer.reach.isolated",
		description = "ds.composer.reach.isolated_hint",
	}),
	}
end

local function menu_row(props: ContainerProps): Node
	local row = table.clone(props)
	Menu.look(row)
	return ui.row(row)
end

local glyph = Menu.glyph

local function list_of(given: any): any
	if type(given) == "function" then
		local call: () -> any = given
		return call()
	elseif type(given) == "userdata" then
		local state: State<any> = given
		return state:get()
	end
	return given or {}
end

local function choice_mark(current: () -> Choice, ink: string?): Node
	return ui.presence(function(): string
		local c = current()
		return if c.hue or c.src or c.emoji then "tile" else "icon"
	end, function(kind: string): Node
		if kind == "tile" then
			return Tile {
				label = function(): string?
					return current().label
				end,
				hue = function(): string?
					return current().hue
				end,
				src = function(): string?
					return current().src
				end,
				emoji = function(): string?
					return current().emoji
				end,
				project = function(): string?
					return (current() :: any).project
				end,
				size = 18,
			}
		end
		return glyph(function(): Icon.Name
			return current().icon or "monitor"
		end, ink)
	end)
end

local function fixed_row(label: Message, current: () -> Choice): Node
	return ui.menu_item(Menu.look {
		label = label,
		disabled = true,
		cursor = "default",
		hover = {},
		active = {},
		choice_mark(current, "$text.disabled"),
		FadeText {
			function()
				return current().label
			end,
			text_size = "$font.size.md",
			color = "$text.disabled",
			grow = 1,
		},
	})
end

local function submenu(
	corridor: Menu.Corridor,
	label: Message,
	value: State<string?>,
	choices: { Choice } | () -> { Choice },
	fallback: number | () -> number,
	search: string?,
	actions: { Dropdown.Action }?,
	unlisted: ({ Choice } | () -> { Choice })?,
	on_choose: ((v: string) -> ())?,
	on_fix: ((v: string) -> ())?,
	view: number?
): Node
	local function current(): Choice
		local v = value:get()
		local listed = list_of(choices) :: { Choice }
		for _, list in { listed, list_of(unlisted) :: { Choice } } do
			for _, c in list do
				if c.value == v then
					return c
				end
			end
		end
		local at: number = if type(fallback) == "function" then fallback() else fallback
		return listed[at] or listed[1] or { value = "", label = "" }
	end
	return Dropdown {
		corridor = corridor,
		on_choose = on_choose,
		on_fix = on_fix,
		value = value,
		items = choices,
		actions = actions,
		label = label :: any,
		search = search or false,
		width = 260,
		view = view,
		submenu = true,
		-- The menu item ends five points inside the panel. Keep two points between panels.
		placement = { side = "right", align = "start", offset = 7 },
		trigger = function(menu: Dropdown.Menu): Node
			return ui.menu_item(Menu.look {
				label = label,
				bg = function()
					return if menu.open:get() then "$hover" else "#00000000"
				end,
				on_mount = menu.on_mount,
				on_click = menu.on_click,
				on_hover = menu.on_hover,
				on_pointer_move = menu.on_pointer_move,
				choice_mark(current),
				FadeText {
					function()
						return current().label
					end,
					text_size = "$font.size.md",
					color = "$text.primary",
					grow = 1,
				},
				ui.show(function()
					return current().warn == true
				end, ui.div {
					self = "center",
					shrink = 0,
					color = "$warning",
					Icon { name = "wifi-off", size = 12 },
				}),
				Menu.chevron(),
			})
		end,
	}
end

export type Project = {
	value: string,
	label: string,
	hue: string?,
	src: string?,
	emoji: string?,
	warn: boolean?,
	disabled: boolean?,
	description: string?,
	plain: boolean?,
}
local NO_PROJECT = "none"
-- Both Boxes stand last, each with a sentence under it: tall enough that they're in sight beside a few computers.
local DEVICES_VIEW = 340

local function device_of(device: State<string?>?, devices: any): Device?
	if not device or not devices then
		return nil
	end
	local chosen = device:get()
	for _, d in list_of(devices) :: { Device } do
		if d.value == chosen then
			return d
		end
	end
	return nil
end

local function on_cloud(device: State<string?>?, devices: any): boolean
	local d = device_of(device, devices)
	return d ~= nil and d.cloud == true
end

-- A machine of its own, Cloud's or a Box: it works in a project, and has no second checkout to choose.
local function apart(device: State<string?>?, devices: any): boolean
	local d = device_of(device, devices)
	return d ~= nil and (d.cloud == true or d.box == true)
end

local function machine_icon(d: { cloud: boolean?, box: boolean? }): Icon.Name
	return if d.cloud then "cloud" elseif d.box then "box" else "monitor"
end

local function work_in(
	corridor: Menu.Corridor,
	project: State<string?>?,
	projects: ({ Project } | State<{ Project }> | () -> { Project })?,
	on_new_project: (() -> ())?,
	checkout: State<string?>?,
	device: State<string?>?,
	devices: ({ Device } | State<{ Device }> | () -> { Device })?,
	reach: State<string?>?,
	reach_default: (() -> string?)?,
	carry: State<boolean>?,
	can_carry: (() -> boolean)?,
	on_fix: ((value: string) -> ())?
): Node
	local rows: { Node } = {
		Menu.Heading { locale.t("ds.composer.work_in") },
	}
	if device and devices then
		local function choices(): { Choice }
			local out: { Choice } = {}
			for _, d in list_of(devices) :: { Device } do
				table.insert(out, {
					value = d.value,
					label = d.label,
					icon = machine_icon(d),
					tag = if d.you then locale.s("ds.composer.device.you") elseif d.fix then locale.s("ds.composer.device.set_up") else nil,
					warn = d.offline,
					description = d.description,
					disabled = d.disabled,
					fix = d.fix,
				})
			end
			return out
		end
		table.insert(
			rows,
			ui.show(function(): boolean
				return #choices() > 0
			end, submenu(corridor, locale.t("ds.composer.device.label"), device, choices, 1, locale.s("ds.composer.device.search"), nil, nil, nil, on_fix, DEVICES_VIEW))
		)
	end
	if project and projects then
		local function choices(): { Choice }
			local out: { Choice } = {}
			for _, p in list_of(projects) :: { Project } do
				local icon: Icon.Name? = if p.hue or p.src or p.emoji then nil else "folder"
				table.insert(out, {
					value = p.value,
					label = p.label,
					hue = p.hue,
					src = p.src,
					emoji = p.emoji,
					icon = icon,
					warn = p.warn,
					disabled = p.disabled,
					description = p.description,
				})
			end
			return out
		end
		local p = project
		table.insert(
			rows,
			submenu(corridor, locale.t("ds.composer.project.label"), project, choices, 1, locale.s("ds.composer.project.search"), {
				worded({
					icon = "close",
					on_click = function()
						p:set(NO_PROJECT)
					end,
					shown = function(): boolean
						return not apart(device, devices)
					end,
				}, { label = "ds.composer.project.none_action" }),
				worded({ icon = "plus", on_click = on_new_project }, { label = "ds.composer.project.new" }),
			}, function(): { Choice }
				return { worded({ value = NO_PROJECT, icon = "folder" }, { label = "ds.composer.project.none" }) }
			end)
		)
	end
	if checkout then
		local function plain(): boolean
			if not project or not projects then
				return false
			end
			local v = project:get()
			for _, pr in list_of(projects) :: { Project } do
				if pr.value == v then
					return pr.plain == true
				end
			end
			return false
		end
		table.insert(
			rows,
			ui.show(function(): boolean
				return (project == nil or project:get() ~= NO_PROJECT) and not plain() and not apart(device, devices)
			end, submenu(corridor, locale.t("ds.composer.checkout.label"), checkout, CHECKOUTS, 2))
		)
	end
	if carry and can_carry then
		table.insert(rows, ui.show(can_carry, switch_row(carry, "pen", "ds.composer.carry.label", "ds.composer.carry.hint")))
	end
	if reach and reach_default then
		table.insert(
			rows,
			ui.show(function(): boolean
				return on_cloud(device, devices) and reach_default() ~= nil
			end, submenu(corridor, locale.t("ds.composer.reach.label"), reach, REACHES, 2))
		)
	end
	return ui.column { w_full = true, gap = "$wavex.list.gap", table.unpack(rows) }
end

local function fixed_work_in(corridor: Menu.Corridor, fixed: () -> Fixed?, on_reach: ((reach: string) -> ())?): Node
	local function f(): Fixed
		return fixed() or { worktree = false }
	end
	local rows: { Node } = {
		Menu.Heading { locale.t("ds.composer.work_in") },
		ui.show(function(): boolean
			return f().device ~= nil
		end, fixed_row(locale.t("ds.composer.device.label"), function(): Choice
			local it = f()
			return { value = it.device or "", label = it.device or "", icon = machine_icon(it) }
		end)),
		fixed_row(locale.t("ds.composer.project.label"), function(): Choice
			local it = f()
			if it.project then
				return { value = it.project, label = it.project, hue = it.hue, src = it.src, emoji = it.emoji }
			end
			return worded({ value = NO_PROJECT, icon = "folder" }, { label = "ds.composer.project.none" })
		end),
		ui.show(function(): boolean
			local it = f()
			return it.project ~= nil and not it.cloud and not it.box
		end, fixed_row(locale.t("ds.composer.checkout.label"), function(): Choice
			return CHECKOUTS()[if f().worktree then 2 else 1]
		end)),
	}
	if on_reach then
		local reach = ui.use_state(nil :: string?)
		ui.effect(function()
			local now = f().reach
			if reach:peek() ~= now then
				reach:set(now)
			end
		end)
		table.insert(
			rows,
			ui.show(function(): boolean
				return f().cloud == true and f().reach ~= nil
			end, submenu(corridor, locale.t("ds.composer.reach.label"), reach, REACHES, 2, nil, nil, nil, on_reach))
		)
	end
	return ui.column { w_full = true, gap = "$wavex.list.gap", table.unpack(rows) }
end

local function ring(used: number | () -> number, usage: (() -> Usage?)?, side: () -> string): Node
	local function fraction(): number
		if usage then
			return context_usage.fraction(usage()) or 0
		end
		return math.clamp(if type(used) == "function" then used() else used, 0, 1)
	end
	local function build(at: string?): Node
		return ui.row {
			id = "composer-context",
			h = CHIP_H,
			px = "$wavex.space.tight",
			items = "center",
			rounded = CHIP_RADIUS,
			hover = { bg = "$hover" },
			focusable = usage ~= nil,
			label = locale.t("ds.composer.context_used"),
			tooltip = if usage then context_usage.Card { usage = usage } else nil,
			tooltip_placement = if at then { side = at, align = "end", offset = 8 } else nil,
			tooltip_delay = 150,
			context_usage.Ring { fraction = fraction },
		}
	end
	if not usage then
		return build(nil)
	end
	return ui.presence(side, build)
end

type Place = {
	device: (() -> string?)?,
	project: () -> Project?,
	in_project: () -> boolean,
	branch: () -> string,
	glyph: () -> Icon.Name?,
	folded: () -> boolean,
	on_measures: ((name: number, branch: number, device: number) -> ())?,
}
local function place_line(p: Place): { Child }
	local function has_project(): boolean
		return p.project() ~= nil
	end
	local function name(): string
		local pr = p.project()
		return if pr then pr.label else locale.s("ds.composer.project.none")
	end
	local function unfolded(): boolean
		return not p.folded()
	end
	local natural, branch_natural, device_natural = ui.ref(), ui.ref(), ui.ref()
	local function device_name(): string
		return if p.device then p.device() or "" else ""
	end
	local function has_device(): boolean
		return device_name() ~= ""
	end
	local function branch_min(): number
		return math.min(BRANCH_FLOOR, math.ceil(branch_natural.width or BRANCH_FLOOR))
	end
	if p.on_measures then
		local on_measures = p.on_measures
		ui.effect(function()
			local name_w, branch_w = natural.width, branch_natural.width
			if name_w and branch_w then
				on_measures(
					if has_project() or not p.in_project() then name_w else 0,
					if p.in_project() then branch_w else 0,
					if has_device() then (device_natural.width or 0) + PLACE_CHEVRON else 0
				)
			end
		end)
	end
	local function lead(): string
		return if p.in_project() then p.glyph() or "folder" else "folder"
	end
	return {
		ui.text {
			name,
			ref = natural,
			absolute = true,
			left = 0,
			top = 0,
			opacity = 0,
			pointer_events = "none",
			aria_hidden = true,
		},
		ui.text {
			p.branch,
			ref = branch_natural,
			absolute = true,
			left = 0,
			top = 0,
			opacity = 0,
			pointer_events = "none",
			aria_hidden = true,
		},
		ui.text {
			device_name,
			ref = device_natural,
			absolute = true,
			left = 0,
			top = 0,
			opacity = 0,
			pointer_events = "none",
			aria_hidden = true,
		},
		ui.presence(lead, function(kind: string): Node
			return ui.div { class = `place-lead-{kind}`, Icon { name = kind :: Icon.Name, size = 12 } }
		end, { shrink = 0, w = 12, h = 12, items = "center", justify = "center", id = "composer-place-lead" }),
		ui.show(function(): boolean
			return unfolded() and has_device()
		end, ui.row {
			shrink = 1,
			min_w = function(): number
				return PLACE_CHEVRON + math.min(DEVICE_MIN, math.ceil(device_natural.width or DEVICE_MIN))
			end :: any,
			gap = "$space.1",
			items = "center",
			FadeText {
				device_name,
				roll = true,
				id = "composer-place-device",
				mb = LIFT,
				max_w = DEVICE_MAX,
				shrink = 1,
				fade = 16,
			},
			ui.div {
				shrink = 0,
				color = "$text.disabled",
				aria_hidden = true,
				Icon { name = "alt-arrow-right-bold", size = 10 },
			},
		}),
		ui.show(function(): boolean
			return unfolded() and (has_project() or not p.in_project())
		end, FadeText {
			name,
			roll = true,
			id = "composer-place-project",
			mb = LIFT,
			min_w = function(): number
				return math.min(PROJECT_MIN, math.ceil(natural.width or PROJECT_MIN))
			end :: any,
			max_w = PROJECT_MAX,
			shrink = 1,
			fade = 16,
		}),
		ui.show(function(): boolean
			return unfolded() and p.in_project() and p.branch() ~= ""
		end, ui.row {
			shrink = 1000,
			min_w = function(): number
				return (if has_project() then 14 else 0) + branch_min()
			end :: any,
			overflow = "hidden",
			gap = "$space.1",
			items = "center",
			ui.show(has_project, ui.div {
				shrink = 0,
				color = "$text.disabled",
				aria_hidden = true,
				Icon { name = "alt-arrow-right-bold", size = 10 },
			}),
			FadeText {
				p.branch,
				roll = true,
				id = "composer-place-branch",
				mb = LIFT,
				min_w = branch_min :: any,
				max_w = BRANCH_MAX,
				shrink = 1,
				fade = 16,
			},
		}),
	}
end

local lightboxes = 0

return ui.component(function(props: Props): Node
	local TRAY_GAP, TRAY_TUCK = "wavex.space.tight", 40
	local function tray_gap(): number
		local _ = ui.theme.current:get()
		return (ui.theme.get(TRAY_GAP) :: number?) or 6
	end
	local function tray_h(): number
		return CHIP_H + tray_gap() * 2 + TRAY_TUCK
	end
	local value = props.value
	local running = props.running
	local spoken = props.dictation
	if spoken then
		props.dictating, props.on_cancel_dictation = spoken.dictating, spoken.cancel
	end
	local field = if spoken then spoken.editor else ui.ref()
	local pill = ui.ref()

	local function kept<T>(key: string, initial: T): State<T>
		return if props.keep then ui.state(`composer:{props.keep}:{key}`, initial) else ui.use_state(initial)
	end
	local pill_w = kept("pill_w", 0)
	local metrics = TextMetrics.use {
		value = value,
		keep = props.keep,
		editor = field,
		width = function(peek: boolean?): number
			return Layout.measurement(if peek then pill_w:peek() else pill_w:get()).width
		end,
		estimate = function(line_height: number): Layout.Sample?
			local line = ui.theme.get("wavex.composer.line")
			if type(line) == "number" and math.abs(line - line_height) > 0.01 then
				return nil
			end
			local capped = Layout.capped_lines(line_height)
			return Layout.estimate_lines(1 + #value:find("\n", { limit = capped - 1 }), line_height)
		end,
	}
	local head_h_seen = kept("head_h", 0)
	local trailing_seen = kept("trailing_w", 0)
	local footer_w = kept("footer_w", 0)
	local right_w = kept("right_w", 0)
	local model_w = kept("model_w", 0)
	local access_w = kept("access_w", 0)
	local where_w = kept("where_w", 0)
	local name_w = kept("name_w", 0)
	local branch_w = kept("branch_w", 0)
	local device_w = kept("device_w", 0)
	local place_known = kept("place_known", false)
	local folded = kept("fold", { level = 0, access_at = {} } :: Folded)
	local function measure(into: State<number>, axis: "w" | "h"): (size: Size, _el: Element) -> ()
		return function(size: Size, _el: Element)
			local v = if axis == "w" then size.w else size.h
			if math.abs(into:peek() - v) >= 0.5 then
				into:set(v)
			end
		end
	end

	local function place_measures(name: number, branch: number, device: number)
		if math.abs(name_w:peek() - name) >= 0.5 then
			name_w:set(name)
		end
		if math.abs(device_w:peek() - device) >= 0.5 then
			device_w:set(device)
		end
		if math.abs(branch_w:peek() - branch) >= 0.5 then
			branch_w:set(branch)
		end
		if not place_known:peek() then
			place_known:set(true)
		end
	end

	local function has_text(): boolean
		return Draft.has_text(value)
	end
	local function disabled(): boolean
		return read(props.disabled) == true
	end
	local function plain(): boolean
		return props.plain ~= nil and props.plain()
	end
	local function access_blocked(): boolean
		return not plain()
			and props.access ~= nil
			and props.access_auto ~= nil
			and props.access:get() == "auto"
			and not props.access_auto()
	end
	local function dictating(): boolean
		return props.dictating ~= nil and props.dictating:get()
	end
	local function question(): ask.Question?
		return if props.question then props.question:get() else nil
	end
	local function approval(): ask.Approval?
		return if props.approval then props.approval:get() else nil
	end
	local function plan(): ask.Plan?
		return if props.plan_ask then props.plan_ask:get() else nil
	end
	local function asking(): boolean
		return question() ~= nil or approval() ~= nil or plan() ~= nil
	end
	-- The card's question, where the card leads (more than one thing asked, answers kept until sent).
	local function card(): ask.Question?
		local q = question()
		return if q and q.card then q else nil
	end
	-- Whether the agent can take a message into the turn it is in.
	local function can_steer(): boolean
		local c = props.can_steer
		if type(c) == "function" then
			return c()
		end
		return c ~= false
	end
	-- The option the arrow keys are on, from the top each time the question changes.
	local option_at = ui.use_state(0)
	ui.effect(function()
		local q = question()
		local _ = if q then `{q.text}:{q.page or 1}` else ""
		option_at:set(0)
	end)
	local function has_cargo(): boolean
		return props.cargo ~= nil and #props.cargo:get() > 0
	end
	local function picked(): number
		local n = 0
		if props.chosen then
			for _, on in props.chosen:get() do
				if on then
					n += 1
				end
			end
		end
		return n
	end
	local function can_answer(): boolean
		return picked() > 0 or has_text()
	end
	-- What is picked and typed for the question shown, as its answer.
	local function collected(): Answer
		local q = question()
		local values: { string } = {}
		if q and props.chosen then
			for _, o in q.options do
				if props.chosen:peek()[o.value] then
					table.insert(values, o.value)
				end
			end
		end
		return { values = values, text = value:peek() }
	end
	local function answer()
		if not question() or not can_answer() then
			return
		end
		if props.on_answer then
			props.on_answer(collected())
		end
		value:set("")
	end
	local function deliver(aside: boolean, how: string?)
		if spoken and spoken.before_send() then
			return
		end
		local text = value:peek()
		if plan() ~= nil then
			-- Words typed under a plan are what should change in it: the plan goes back with them.
			if string.find(text, "%S") and props.on_plan then
				props.on_plan("changes", text)
				value:set("")
			end
			return
		end
		if approval() ~= nil then
			-- Words typed under an approval say what to do instead: the command is denied and they go as the next message.
			if not string.find(text, "%S") then
				return
			end
			if props.on_deny then
				props.on_deny()
			end
		elseif asking() then
			answer()
			return
		end
		if not string.find(text, "%S") and not has_cargo() then
			return
		end
		if access_blocked() then
			return
		end
		if props.on_send and props.on_send(text, aside, how) == false then
			return
		end
		value:set("")
	end
	local function send()
		deliver(false)
	end
	if spoken then
		spoken.send = send
	end
	local function stopping(): boolean
		return running ~= nil and running:get() and not has_text() and not has_cargo() and not asking() and not dictating()
	end

	-- The text's top in the card, once the geometry below is made.
	local geometry_seen: { get: (() -> number)? } = {}
	local m = mentions.use {
		field = field,
		value = value,
		atoms = props.atoms,
		sources = props.mentions or {},
		enabled = props.mention_enabled,
		empty = props.mention_empty,
		on_choose = props.on_mention,
		on_token = props.on_mention_token,
		key = props.draft_key,
		sections = props.mention_sections,
		face = props.mention_face,
		in_view = function(): boolean
			return (pill_w:get() or 0) > 0
		end,
		lift = function(): number
			local g = geometry_seen.get
			return if g then g() else 0
		end,
	}
	if props.atoms then
		local atoms_state = props.atoms
		ComposerAtoms.bind_editor(atoms_state, field)
		ui.effect(function()
			local _ = ui.theme.current:get()
			local cur = ComposerAtoms.live(atoms_state)
			if #cur > 0 then
				atoms_state:set(ComposerAtoms.restyle(cur))
			end
		end)
	end
	if props.focus then
		local focus = props.focus
		ui.effect(function()
			if focus:get() <= 0 then
				return
			end
			local el = field:peek()
			if el then
				el:focus()
				local n = #value:peek()
				el:set_selection_bytes(n, n)
			end
		end)
	end

	local narrow = props.narrow or function(): boolean
		local w = pill_w:get()
		return (if w > 0 then w else 1000) < NARROW
	end

	local previous_text_expanded = ui.use_state(read(props.expanded) == true)
	local function layout_input(): Layout.Input
		local _ = ui.theme.current:get()
		return {
			width = pill_w:get(),
			sample = metrics.sample:get(),
			trailing_width = trailing_seen:get(),
			control_corner = control.nest("$wavex.composer.radius", Layout.BORDER),
			header_height = head_h_seen:get(),
			header_gap = head_gap(),
			expanded = read(props.expanded) == true,
			cargo = has_cargo(),
			asking = asking(),
			dictating = dictating(),
			multiline = Draft.multiline(value),
			-- A plain composer has no attach button at the start of the line: its text takes the place.
			leading = not plain(),
		}
	end
	local target_geometry = ui.use_state(Layout.calculate(layout_input(), previous_text_expanded:peek()))
	ui.effect(function()
		local next = Layout.calculate(layout_input(), previous_text_expanded:peek())
		ui.batch(function()
			previous_text_expanded:set(next.next_text_expanded)
			if not Layout.same_target(target_geometry:peek(), next) then
				target_geometry:set(next)
			end
		end)
	end)
	ui.effect(function()
		local w = pill.width
		if w ~= nil and math.abs(pill_w:peek() - w) >= 0.5 then
			pill_w:set(w)
		end
	end)
	local settlement = ui.computed(function()
		local metrics_now = metrics.result:get()
		local actual = pill.height
		return { revision = metrics_now.revision,
			status = if metrics_now.status == "ready" and actual ~= nil
				and math.abs(actual - target_geometry:get().height) < 0.5 then "ready" else "pending" }
	end)
	local transition = ComposerMotion.use(target_geometry, props.snap, settlement)
	local frame_geometry = transition.frame
	local editor_height = ui.computed(function(): number
		return ComposerMotion.editor_height(
			frame_geometry:get(),
			transition.destination:get(),
			metrics.pending:get(),
			pill_w:peek()
		)
	end)
	local editor_width = ui.computed(function(): Length
		local g = frame_geometry:get()
		local dest = transition.destination:get()
		local live = if math.abs(g.text.left - dest.text.left) > 0.01
			or math.abs(g.text.right - dest.text.right) > 0.01
			then pill_w:get()
			else nil
		return ComposerMotion.editor_width(g, dest, live) or "100%"
	end)
	local view_geometry = ui.computed(function(): ViewGeometry
		local g = frame_geometry:get()
		local clip_h = ComposerMotion.clip_height(g, transition.destination:get())
		return { height = g.height, header_height = g.header_height,
			text = { left = g.text.left, right = g.text.right, top = g.text.top, height = clip_h },
			controls = g.controls, tray_inset = g.tray_inset }
	end)
	geometry_seen.get = function(): number
		return view_geometry:get().text.top
	end
	local function presented(select: (ViewGeometry) -> number): () -> number
		return function(): number
			return select(view_geometry:get())
		end
	end

	-- The plus: the file picker, or a menu where there is more to add than files.
	local plus_open = ui.use_state(false)
	local plus_button = Button {
		id = "composer-plus",
		tone = "ghost",
		size = "sm",
		icon = true,
		label = locale.t("ds.composer.attach"),
		disabled = disabled,
		expanded = function(): boolean
			return plus_open:get()
		end,
		on_click = function()
			local more = if props.plus_items then props.plus_items() else {}
			if #more == 0 then
				if props.on_attach then
					props.on_attach()
				end
				return
			end
			plus_open:set(not plus_open:peek())
		end,
		Icon { name = "plus", size = 16 },
	}
	local function plus_row(label: string, icon: string?, run: (() -> ())?): Node
		return ui.menu_item(Menu.look({
			label = label,
			on_click = function()
				plus_open:set(false)
				if run then
					run()
				end
			end,
			Menu.glyph((icon or "paperclip") :: any),
			ui.text { label, literal = true, grow = 1, text_size = "$font.size.md", line_height = "$font.line.md", color = "$text.primary" },
		}))
	end
	local plus = if props.plus_items
		then ui.row {
			items = "center",
			ui.menu(Menu.panel {
				open = plus_open,
				anchor = plus_button,
				label = locale.t("ds.composer.attach"),
				placement = { side = "top", align = "start", offset = 6 },
				w = 240,
				ui.presence(function(): string?
					return if plus_open:get() then "open" else nil
				end, function(): Node
					local rows: { Node } = { plus_row(locale.s("ds.composer.attach_files"), "paperclip", props.on_attach) }
					for _, e in (props.plus_items :: () -> { any })() do
						table.insert(rows, plus_row(e.label, e.icon, e.on_select))
					end
					return ui.column { id = "composer-plus-menu", w_full = true, p = "$space.1", gap = "$wavex.list.gap", table.unpack(rows) }
				end),
			}),
		}
		else plus_button
	local attach = ui.show(dictating, Button {
		tone = "ghost",
		size = "sm",
		icon = true,
		label = locale.t("ds.composer.cancel_dictation"),
		on_click = props.on_cancel_dictation,
		Icon { name = "close", size = 16 },
	}, plus)
	local function side(): string
		local below = props.menus_below
		local on = if type(below) == "function" then below() else below == true
		return if on then "bottom" else "top"
	end
	local function left_fold(lv: number): number
		return math.clamp(lv - 1, 0, 3)
	end
	local function model_fold(lv: number): number
		return if lv == 0 then 0 elseif lv >= 5 then 2 else 1
	end
	local function where_min(lv: number): number
		if not place_known:get() then
			return BRANCH_MIN
		end
		local n, b, d = name_w:get(), branch_w:get(), device_w:get()
		if lv >= 2 then
			return PLACE_CHROME + math.min(n, PROJECT_MIN) + math.min(b, BRANCH_FLOOR) + math.min(d, DEVICE_MIN + PLACE_CHEVRON)
		end
		return PLACE_CHROME + math.min(n, PROJECT_MAX) + math.min(b, BRANCH_KEEP) + math.min(d, DEVICE_KEEP + PLACE_CHEVRON)
	end
	local was = folded:peek()
	local access_at: { [number]: number } = {}
	for k, v in was.access_at do
		access_at[tonumber(k) :: number] = v
	end
	local where_icon: number? = was.where_icon
	local model_at: { [number]: number } = {}
	for k, v in was.model_at or {} do
		model_at[tonumber(k) :: number] = v
	end
	local model_says: string? = nil
	local level = was.level
	local tried = ui.use_state(0)
	local retry = false
	local fold = ui.computed(function(): number
		tried:get()
		local f, r, m = footer_w:get(), right_w:get(), model_w:get()
		if f <= 0 or r <= 0 or m <= 0 then
			return level
		end
		local a = if props.access then access_w:get() else 0
		local w = if props.branch then where_w:get() else 0
		if (props.access and a <= 0) or (props.branch and w <= 0) then
			return level
		end
		local says = `{props.model:get()}/{props.effort:get()}`
		if says ~= model_says then
			if model_says ~= nil then
				table.clear(model_at)
			end
			model_says = says
		end
		access_at[math.min(left_fold(level), 2)] = a
		if left_fold(level) >= 3 then
			where_icon = math.max(where_icon or 0, w)
		end
		model_at[model_fold(level)] = m
		local chips = (if props.branch then 1 else 0) + (if props.access then 1 else 0)
		-- The footer's own padding: the tray's inset on the tray, none under a bare field.
		local over_art = props.over_art
		local sides = if over_art and over_art() then view_geometry:get().tray_inset * 2 else 0
		local room = f - sides - FOOTER_GAP * math.max(chips, 1) - (r - m)
		local function needs(lv: number): number?
			local left = left_fold(lv)
			local access_w = access_at[math.min(left, 2)]
			local where_w = if not props.branch then 0 elseif left >= 3 then where_icon else where_min(left)
			local chip_w = model_at[model_fold(lv)]
			if access_w == nil or where_w == nil or chip_w == nil then
				return nil
			end
			return access_w + where_w + chip_w
		end
		local next = 5
		for lv = 0, 4 do
			local need = needs(lv)
			if need == nil or need + (if lv < level then 8 else 0) <= room then
				next = lv
				break
			end
		end
		if next ~= level and needs(next) == nil then
			retry = true
		end
		level = next
		return level
	end)
	ui.effect(function()
		local now = fold:get()
		if retry then
			retry = false
			ui.after(16, function()
				tried:set(tried:peek() + 1)
			end)
		end
		local at: { [string]: number } = {}
		for k, v in access_at do
			at[tostring(k)] = v
		end
		local chip_at: { [string]: number } = {}
		for k, v in model_at do
			chip_at[tostring(k)] = v
		end
		folded:set { level = now, access_at = at, where_icon = where_icon, model_at = chip_at }
	end)

	local model = ui.presence(side, function(at: string): Node
		return ModelPicker {
			model = props.model,
			effort = props.effort,
			fast = props.fast,
			options = props.options,
			harnesses = props.harnesses :: any,
			models = props.models :: any,
			loading = props.models_loading,
			refreshing = props.models_refreshing,
			model_label = props.model_label,
			default_model = props.default_model,
			accounts = props.accounts,
			account_group = props.account_group,
			on_account = props.on_account,
			on_accounts_open = props.on_accounts_open,
			placement = { side = at, align = "end", offset = 6 },
			open_with = props.open_model,
			showing = props.model_open,
			after = if props.model_after then props.model_after() else nil,
			after_when = props.model_after_when,
			over = props.model_over,
			fold = function(): number
				return model_fold(fold:get())
			end,
		}
	end)

	local access: Node? = nil
	if props.access then
		local plan = props.plan
		access = Dropdown {
			fold = function()
				return math.min(left_fold(fold:get()), 2)
			end,
			accent = if plan
				then function()
					return plan:get()
				end
				else nil,
			value = props.access,
			items = function(): { Dropdown.Item }
				local chosen = props.access and props.access:get()
				return ACCESS(props.access_auto ~= nil and props.access_auto(), chosen)
			end,
			tone = "chip",
			label = locale.t("ds.composer.access.label") :: any,
			search = false,
			width = 300,
			detail = if plan
				then function()
					return if plan:get() then locale.s("ds.composer.plan.short") else ""
				end
				else nil,
			extra = if plan then plan_row(plan) else nil,
			placement = { side = "bottom", align = "start", offset = 6 },
		}
	end
	local mic = ui.show(dictating, Button {
		tone = "accent",
		size = "sm",
		icon = true,
		label = locale.t("ds.composer.stop_dictating"),
		on_click = props.on_dictate,
		ui.div { w = 10, h = 10, rounded = ui.raw(3, "the stop glyph's corner"), bg = "$accent.text" },
	}, Button {
		tone = "ghost",
		size = "sm",
		icon = true,
		label = locale.t("ds.composer.dictate"),
		disabled = disabled,
		on_click = props.on_dictate,
		Icon { name = "microphone", size = 16 },
	})
	local function send_control(): Node
		return Button {
			shape = "pill",
			size = "sm",
			icon = true,
			label = function()
				if running and running:get() then
					local how = if props.send_default then props.send_default() else "queue"
					if how == "steer" and not can_steer() then
						how = "queue"
					end
					return locale.s(`ds.composer.{how}_message`)
				end
				return locale.s("ds.composer.send_message")
			end,
			disabled = function()
				return disabled() or access_blocked() or not (has_text() or has_cargo() or dictating())
			end,
			on_press = if spoken then spoken.on_send_press else nil,
			on_click = send,
			Icon { name = "arrow-up", size = 16 },
		}
	end
	local send_button = ui.show(
		access_blocked,
		ui.div {
			relative = true,
			send_control(),
			ui.div {
				absolute = true,
				left = 0,
				right = 0,
				top = 0,
				bottom = 0,
				tooltip = Tooltip { locale.t("ds.composer.send_auto_unavailable") },
			},
		},
		send_control()
	)
	-- While the agent works and something is typed: the ways it can go, each with its key, beside the send button.
	local ways_open = ui.use_state(false)
	local ways: Node? = nil
	if props.send_how then
		local Kbd = require("@self/kbd")
		local WAYS = {
			{ how = "steer", label = "ds.composer.way.steer", hint = "ds.composer.way.steer_hint" },
			{ how = "queue", label = "ds.composer.way.queue", hint = "ds.composer.way.queue_hint" },
			{ how = "interrupt", label = "ds.composer.way.interrupt", hint = "ds.composer.way.interrupt_hint" },
		}
		local opener = IconButton {
			icon = "alt-arrow-up",
			size = "md",
			tone = "quiet",
			label = locale.t("ds.composer.ways"),
			tooltip = locale.s("ds.composer.ways"),
			expanded = function(): boolean
				return ways_open:get()
			end,
			on_click = function()
				ways_open:toggle()
			end,
		}
		local lit = ui.use_state(0)
		local function rows(steers: boolean): Node
			local els: { any } = {}
			local out: { Node } = {}
			for i, w in WAYS do
				local off = w.how == "steer" and not steers
				local ink = if off then "$text.disabled" else "$text.primary"
				local keys = if props.send_keys then props.send_keys()[w.how] else nil
				table.insert(out, ui.menu_item(Menu.lights(Menu.look({
					label = locale.s(w.label),
					disabled = off,
					on_click = function()
						ways_open:set(false)
						deliver(false, w.how)
					end,
					ui.column {
						grow = 1,
						min_w = 0,
						gap = "$wavex.space.hair",
						ui.text { locale.t(w.label), text_size = "$font.size.md", line_height = "$font.line.md", color = ink },
						ui.text {
							-- Where the agent can't be steered, the row says so instead of what steering does.
							locale.t(if off then "ds.composer.way.steer_none" else w.hint),
							text_size = "$font.size.sm",
							line_height = "$font.line.sm",
							color = "$text.tertiary",
							wrap = true,
						},
					},
					if keys and keys ~= "" then Kbd { keys = keys, look = "plain", size = "md", tone = "quiet" } else nil,
				}, true), i, lit, els)))
			end
			if props.enter_steers and props.on_enter_steers then
				local i = #WAYS + 1
				table.insert(out, ui.div { w_full = true, h = 1, my = "$space.1", bg = "$border.subtle", aria_hidden = true })
				table.insert(out, ui.menu_item(Menu.lights(Menu.look({
					label = locale.s("ds.composer.way.enter_steers"),
					on_click = function()
						(props.on_enter_steers :: (boolean) -> ())(not (props.enter_steers :: () -> boolean)())
					end,
					ui.text { locale.t("ds.composer.way.enter_steers"), grow = 1, text_size = "$font.size.md", line_height = "$font.line.md", color = "$text.primary" },
					ui.div {
						w = 14,
						shrink = 0,
						color = "$accent",
						ui.show(function(): boolean
							return (props.enter_steers :: () -> boolean)()
						end, Icon { name = "check", size = 14 }),
					},
				}), i, lit, els)))
			end
			return ui.column { w_full = true, p = "$space.1", gap = "$wavex.list.gap", table.unpack(out) }
		end
		-- The menu draws its opener where it stands, as the split button's does.
		ways = ui.row {
			items = "center",
			ui.menu(Menu.panel {
				open = ways_open,
				anchor = opener,
				placement = { side = "top", align = "end", offset = 6 },
				w = 300,
				ui.switch(function(): string
					return if can_steer() then "steers" else "queues"
				end, {
					steers = function(): Node
						return rows(true)
					end,
					queues = function(): Node
						return rows(false)
					end,
				}),
			}),
		}
	end
	local stop_button = Button {
		shape = "pill",
		size = "sm",
		icon = true,
		label = locale.t("ds.composer.stop"),
		on_click = props.on_stop,
		ui.div { w = 10, h = 10, rounded = ui.raw(3, "the stop glyph's corner"), bg = "$wavex.primary.text" },
	}
	-- A button's key, said after its word in the button's own ink, a step back.
	local function key_hint(keys: string): Node
		return ui.text {
			ui.shortcut_text(keys),
			aria_hidden = true,
			opacity = 0.7,
			text_size = "$font.size.xs",
			line_height = "$font.line.xs",
		}
	end
	-- A button with its word and, while nothing is typed that would change what it does, its key.
	local function keyed(word: any, keys: string, when: (() -> boolean)?): Node
		return ui.row {
			gap = "$space.2",
			items = "center",
			ui.text { word },
			if when then ui.show(when, key_hint(keys)) else key_hint(keys),
		}
	end
	-- The card's own buttons: put this one aside, send it alone, keep its answer and go on, send all that are kept.
	local function card_controls(): Node
		local function more(): boolean
			local q = card()
			return q ~= nil and (q.pages or 1) > 1
		end
		local function goes_on(): boolean
			local q = card()
			return q ~= nil and (q.left or 0) > 0
		end
		local function to_send(): number
			local q = card()
			if not q then
				return 0
			end
			return (q.saved or 0) + (if not q.done and can_answer() then 1 else 0)
		end
		return ui.row {
			hook = false,
			gap = "$space.2",
			items = "center",
			Button {
				size = "sm",
				tone = "ghost",
				label = locale.t("ds.composer.dismiss"),
				on_click = props.on_close_question,
				keyed(locale.t("ds.composer.dismiss"), "escape", function(): boolean
					return not can_answer()
				end),
			},
			ui.show(more, Button {
				locale.t("ds.composer.send_this_now"),
				size = "sm",
				tone = "ghost",
				disabled = function(): boolean
					local q = card()
					return not can_answer() and not (q and q.done)
				end,
				on_click = function()
					if props.on_send_now and (can_answer() or (card() and (card() :: ask.Question).done)) then
						props.on_send_now(collected())
						value:set("")
					end
				end,
			}),
			ui.show(goes_on, Button {
				size = "sm",
				tone = "secondary",
				label = locale.t("ds.composer.save_next"),
				disabled = function(): boolean
					return not can_answer()
				end,
				on_click = answer,
				keyed(locale.t("ds.composer.save_next"), "enter"),
			}),
			Button {
				size = "sm",
				label = function(): string
					local n = to_send()
					return if more() and n > 1 then locale.s("ds.composer.send_answers_n", { n = n }) else locale.s(if more() then "ds.composer.send_answers" else "ds.composer.submit")
				end,
				disabled = function(): boolean
					return to_send() == 0
				end,
				on_click = function()
					if props.on_send_all then
						props.on_send_all(collected())
						value:set("")
					end
				end,
				ui.row {
					gap = "$space.2",
					items = "center",
					ui.text {
						function(): string
							local n = to_send()
							return if more() and n > 1 then locale.s("ds.composer.send_answers_n", { n = n }) else locale.s(if more() then "ds.composer.send_answers" else "ds.composer.submit")
						end,
					},
					ui.show(function(): boolean
						return not goes_on()
					end, key_hint("enter")),
					ui.show(goes_on, key_hint("cmd+enter")),
				},
			},
		}
	end
	local function plan_controls(): Node
		return ui.row {
			hook = false,
			gap = "$space.2",
			items = "center",
			Button {
				locale.t("ds.composer.plan_reject"),
				size = "sm",
				tone = "ghost",
				on_click = function()
					if props.on_plan then
						props.on_plan("reject", nil)
					end
				end,
			},
			Button {
				size = "sm",
				tone = "secondary",
				label = locale.t("ds.composer.plan_changes"),
				on_click = function()
					if has_text() then
						send()
					else
						-- What should change is typed first, in the field the placeholder asks it in.
						local el = field:peek()
						if el then
							el:focus()
						end
					end
				end,
				keyed(locale.t("ds.composer.plan_changes"), "enter", has_text),
			},
			Button {
				size = "sm",
				label = locale.t("ds.composer.plan_approve"),
				on_click = function()
					if props.on_plan then
						props.on_plan("approve", nil)
					end
				end,
				keyed(locale.t("ds.composer.plan_approve"), "cmd+enter", function(): boolean
					return not has_text()
				end),
			},
		}
	end
	local function ask_controls(): Node
		return ui.row {
			gap = "$space.2",
			items = "center",
			ui.show(function(): boolean
				return card() ~= nil
			end, card_controls()),
			ui.show(function(): boolean
				return plan() ~= nil
			end, plan_controls()),
			ui.show(function()
				local q = question()
				return q ~= nil and not q.card and (q.page or 1) > 1
			end, Button { locale.t("ds.composer.back"), size = "sm", tone = "ghost", on_click = props.on_back }),
			ui.show(function()
				local q = question()
				return q ~= nil and not q.card
			end, Button {
				size = "sm",
				label = function()
					local q = question()
					return locale.s(if q and q.pages and (q.page or 1) < q.pages then "ds.composer.next" else "ds.composer.submit")
				end,
				disabled = function()
					return not can_answer()
				end,
				on_click = answer,
				ui.row {
					gap = "$space.2",
					items = "center",
					ui.text {
						function()
							local q = question()
							return locale.s(if q and q.pages and (q.page or 1) < q.pages then "ds.composer.next" else "ds.composer.submit")
						end,
					},
					key_hint("enter"),
				},
			}),
			ui.show(function()
				return approval() ~= nil
			end, ui.row {
				hook = false,
				gap = "$space.2",
				items = "center",
				Button {
					size = "sm",
					tone = "ghost",
					label = locale.t("ds.composer.deny"),
					ui.row {
						gap = "$space.2",
						items = "center",
						ui.text { locale.t("ds.composer.deny") },
						ui.show(function(): boolean
							return not has_text()
						end, key_hint("escape")),
					},
					on_click = function()
						if has_text() then
							send()
						elseif props.on_deny then
							props.on_deny()
						end
					end,
				},
				ui.show(
					function(): boolean
						local always = props.can_always
						if type(always) == "function" then
							return always()
						end
						return always ~= false
					end,
					Button {
						locale.t("ds.composer.always_allow"),
						size = "sm",
						tone = "secondary",
						on_click = function()
							if props.on_approve then
								props.on_approve("always")
							end
						end,
					}
				),
				Button {
					size = "sm",
					label = locale.t("ds.composer.allow"),
					ui.row {
						gap = "$space.2",
						items = "center",
						ui.text { locale.t("ds.composer.allow") },
						ui.show(function(): boolean
							return not has_text()
						end, key_hint("cmd+enter")),
					},
					on_click = function()
						if props.on_approve then
							props.on_approve("once")
						end
					end,
				},
			}),
		}
	end

	local voice_seconds = ui.use_state(0)
	if props.dictating then
		local since = 0
		local stop: (() -> ())? = nil
		ui.effect(function()
			if props.dictating:get() then
				since = os.time()
				voice_seconds:set(0)
				if stop then
					stop()
				end
				stop = ui.every(500, function()
					voice_seconds:set(os.time() - since)
				end)
			elseif stop then
				stop()
				stop = nil
			end
		end)
	end
	local function clock(): string
		local s = voice_seconds:get()
		return `{s // 60}:{string.format("%02d", s % 60)}`
	end
	local function voice_track(): Node
		local track_w = ui.ref()
		return ui.div {
			absolute = true,
			left = presented(function(g) return g.controls.voice.left end),
			right = presented(function(g) return g.controls.voice.right end),
			bottom = presented(function(g) return g.controls.voice.bottom end),
			h = "$wavex.composer.voice.h",
			ref = track_w,
			overflow = "hidden",
			rounded = "$radius.full",
			pointer_events = "none",
			ui.presence(function(): string?
				return if dictating() then `on:{ui.theme.current:get()}` else nil
			end, function(_k: string): Node
				return ui.row {
					absolute = true,
					right = 0,
					top = 0,
					bottom = 0,
					w = function(): number
						return track_w.width or 0
					end,
					pl = "$space.3",
					pr = "$space.3",
					gap = "$space.2",
					items = "center",
					rounded = "$radius.full",
					bg = "$wavex.composer.voice.bg",
					ui.div {
						w = 8,
						h = 8,
						shrink = 0,
						rounded = "$radius.full",
						bg = "$wavex.composer.voice.ink",
					},
					-- The voice's own levels where the recorder gives them; without them a still line, not a wave that says nothing.
					if spoken and spoken.levels and spoken.phase then require("@self/voice_wave").VoiceWave { levels = spoken.levels, phase = spoken.phase } else ui.div {
						grow = 1,
						h = 16,
						min_w = 24,
						items = "center",
						ui.div { w_full = true, h = 1, bg = "$wavex.composer.voice.ink", opacity = 0.5 },
					},
					ui.text {
						clock,
						shrink = 0,
						tabular = true,
						font = "$font.mono",
						text_size = "$font.size.xs",
						color = function()
							return if VOICE_LIMIT - voice_seconds:get() <= VOICE_WARN then "$warning" else "$text.secondary"
						end,
					},
				}
			end, {
				enter = { opacity = { 0, 1 }, x = { 40, 0 }, duration = 320, ease = "out(3)" },
				exit = { opacity = 0, x = 40, duration = 200, ease = "out(3)" },
			}),
		}
	end

	local dropping = props.dropping or ui.use_state(false)

	local cargo_lightbox = props.cargo ~= nil and not props.on_open_cargo
	local cargo_strip: Node? = nil
	if props.cargo then
		local items = props.cargo :: State<{ cargo.Item }>
		local group: string? = nil
		local open_image: ((string) -> ())? = nil
		if cargo_lightbox then
			lightboxes += 1
			local g = `composer{lightboxes}`
			group = g
			open_image = function(id: string)
				local images: { Lightbox.Item } = {}
				local at = nil
				for _, c in items:peek() do
					if (c.kind == "image" or c.kind == "appshot") and c.src and c.src ~= "" then
						table.insert(images, { src = c.src, name = c.name, path = (c :: any).path, key = c.id })
						if c.id == id then
							at = #images
						end
					end
				end
				if at then
					Lightbox.open(images, at, g)
				end
			end
		end
		cargo_strip = ui.show(
			function(): boolean
				return not asking()
			end,
			cargo.Strip {
				items = items,
				on_remove = props.on_remove_cargo,
				on_retry = props.on_retry_cargo,
				on_open = props.on_open_cargo or open_image,
				drag_item = if props.atoms and props.cargo_chip
					then function(item: cargo.Item): any?
						local spec = (props.cargo_chip :: (cargo.Item) -> ComposerAtoms.ChipSpec?)(item)
						if not spec then
							return nil
						end
						return { kind = "cargo_chip", spec = spec }
					end
					else nil,
				drag_preview = if props.atoms and props.cargo_chip
					then function(payload: any): Node
						return ComposerAtoms.chip_preview(if type(payload) == "table" and payload.spec then payload.spec.data else nil)
					end
					else nil,
				source = if group
					then function(item: cargo.Item): { [string]: any }?
						local radius = ui.theme.get("wavex.composer.chip.radius")
						return Lightbox.source(group, item.id, if type(radius) == "number" then radius else 0)
					end
					else nil,
			}
		)
	end

	local head: Node = ui.column {
		on_resize = function(size: Size)
			local v = if has_cargo() or asking() then size.h else 0
			if math.abs(head_h_seen:peek() - v) >= 0.5 then
				head_h_seen:set(v)
			end
		end,
		absolute = true,
		left = 0,
		right = 0,
		top = 0,
		w_full = true,
		ui.presence(function(): string?
			local q = question()
			if q then
				return `question:{q.text}:{q.page or 1}:{q.pages or 1}:{if q.multi then 1 else 0}:{if q.done then 1 else 0}:{q.own or ""}:{q.saved or 0}:{q.left or 0}`
			elseif approval() then
				local a = approval() :: ask.Approval
				return `approval:{a.page or 1}:{a.pages or 1}:{a.title}:{a.command or ""}`
			elseif plan() then
				local p = plan() :: ask.Plan
				return `plan:{p.page or 1}:{p.pages or 1}:{p.text or ""}`
			end
			return nil
		end, function(key: string): Node
			local kind = string.match(key, "^(%a+)")
			if kind == "question" then
				local q = question() :: ask.Question
				return ask.Question {
					question = q,
					chosen = props.chosen or ui.use_state({} :: { [string]: boolean }),
					on_pick = props.on_pick,
					on_close = if q.card then nil else props.on_close_question,
					closes_on_escape = function()
						return (q.page or 1) <= 1 and not can_answer()
					end,
					at = option_at,
					-- A step keeps what is picked and typed here, as Save & next does.
					on_step = if props.on_step
						then function(by: number)
							(props.on_step :: any)(by, collected())
							value:set("")
						end
						else nil,
				}
			elseif kind == "plan" then
				return ask.Plan { plan = plan() :: ask.Plan, on_step = props.on_step }
			end
			return ask.Approval { approval = approval() :: ask.Approval, on_step = props.on_step }
		end, {
			w_full = true,
			enter = { opacity = { 0, 1 }, duration = 200, ease = "outCubic" },
			exit = { opacity = 0, duration = 120 },
		}),
		cargo_strip,
	}

	local function placeholder(): string
		if question() then
			return locale.s(if picked() > 0 then "ds.composer.placeholder.answer_picked" else "ds.composer.placeholder.answer")
		elseif approval() then
			return locale.s("ds.composer.placeholder.instead")
		elseif plan() then
			return locale.s("ds.composer.placeholder.plan_changes")
		elseif
			running
			and running:get()
			and props.can_steer ~= nil
			and not can_steer()
			and (if props.send_default then props.send_default() else "queue") == "steer"
			and not (props.own_placeholder and props.own_placeholder())
		then
			-- Enter steers, but this agent only reads after the turn: the field says Enter queues instead.
			return locale.s("ds.composer.placeholder.queues")
		end
		local own = props.placeholder :: any
		if own == nil then
			return locale.s("ds.composer.placeholder.default")
		end
		return if type(own) == "string" then own else own:get()
	end

	-- A press on the card around the text: the caret to the text, on the line beside the press (its nearest end), else at the end of it.
	local function to_draft(e: any?)
		local el = field:peek()
		if not el then
			return
		end
		el:focus()
		local at: number? = nil
		local x, y = if type(e) == "table" then e.x else nil, if type(e) == "table" then e.y else nil
		local ex, ey, ew, eh = el.x, el.y, el.width, el.height
		if type(x) == "number" and type(y) == "number" and type(ex) == "number" and type(ey) == "number"
			and type(ew) == "number" and type(eh) == "number" and eh > 0 and y >= ey and y <= ey + eh then
			local ok, o = pcall(ui.editor.offset_at, el, math.clamp(x, ex + 0.5, ex + ew - 0.5), y)
			if ok and type(o) == "number" then
				at = o
			end
		end
		local n = at or #value:peek()
		el:set_selection_bytes(n, n)
	end

	-- Whether the text has the keyboard: the card's edge says so, a step darker, with no ring.
	local typing_here = ui.use_state(false)
	local hovered_atom: any = nil
	local drag_restore_sel: { number }? = nil
	local drop_restore_sel: { number }? = nil
	local function accepts_chip_drop(payload: any): boolean
		return props.atoms ~= nil
			and type(payload) == "table"
			and (payload.kind == "composer_atom" or payload.kind == "cargo_chip")
	end
	local function on_chip_drag_over(_payload: any, p: any)
		local el = field:peek()
		if not el then
			return
		end
		if drop_restore_sel == nil then
			local a, b = el:selection_bytes()
			if a ~= nil and b ~= nil then
				drop_restore_sel = { a, b }
			end
		end
		local at = ui.editor.offset_at(el, p.x, p.y)
		if at ~= nil then
			local atoms_state = props.atoms
			if atoms_state then
				at = ComposerAtoms.snap_byte(value:peek(), atoms_state:peek(), at)
			end
			el:focus()
			el:set_selection_bytes(at, at)
		end
	end
	local function on_chip_drag_leave()
		local sel = drop_restore_sel
		drop_restore_sel = nil
		local el = field:peek()
		if sel and el then
			el:set_selection_bytes(sel[1], sel[2])
		end
	end
	local function on_chip_drop(payload: any, p: any)
		drop_restore_sel = nil
		drag_restore_sel = nil
		local atoms_state = props.atoms
		if not atoms_state or type(payload) ~= "table" then
			return
		end
		local el = field:peek()
		local at = if el and p then ui.editor.offset_at(el, p.x, p.y) else nil
		if at == nil then
			at = #value:peek()
		end
		if payload.kind == "composer_atom" and type(payload.id) == "string" then
			ComposerAtoms.move_atom(el, value, atoms_state, payload.id, at)
		elseif payload.kind == "cargo_chip" and type(payload.spec) == "table" then
			local after = ComposerAtoms.insert_at(el, value, atoms_state, at, at, payload.spec, true)
			if el then
				el:focus()
				el:set_selection_bytes(after, after)
			end
		end
	end

	local surface = ui.div {
		ref = pill,
		on_resize = measure(pill_w, "w"),
		relative = true,
		w_full = true,
		h = presented(function(g) return g.height end),
		overflow = "hidden",
		rounded = "$wavex.composer.radius",
		border = Layout.BORDER,
		border_color = "#00000000",
		on_file_hover = if props.on_files or props.drop_overlay ~= false
			then function(inside: boolean)
				dropping:set(inside)
			end
			else nil,
		on_file_drop = if props.on_files or props.drop_overlay ~= false
			then function(files: { any })
				dropping:set(false)
				if props.on_files and not plain() then
					props.on_files(files)
				end
			end
			else nil,
		drop_when = if props.atoms then accepts_chip_drop else nil,
		on_drag_over = if props.atoms then on_chip_drag_over else nil,
		on_drag_leave = if props.atoms then on_chip_drag_leave else nil,
		on_drop = if props.atoms then on_chip_drop else nil,
		ui.div {
			absolute = true,
			left = 0,
			right = 0,
			top = 0,
			bottom = 0,
			cursor = "text",
			focus_on_press = false,
			on_press = to_draft,
		},
		ui.div {
			absolute = true, left = 0, right = 0, top = 0,
			h = presented(function(g) return g.header_height end),
			overflow = "hidden",
			head,
		},
		ui.div {
			absolute = true,
			left = presented(function(g) return g.text.left end),
			right = presented(function(g) return g.text.right end),
			top = presented(function(g) return g.text.top end),
			h = presented(function(g) return g.text.height end),
			overflow = "hidden",
			ui.textarea(EditorMenu.on({
				ref = field,
				value = value,
				atoms = props.atoms,
				atom_style = if props.atoms
					then { bg = "$wavex.chip.bg", color = "$text.primary", padding = { 2, 7, 2.4 }, radius = 5 }
					else nil,
				on_atom_hover = if props.atoms
					then function(atom: any)
						hovered_atom = atom
					end
					else nil,
				on_atom_press = if props.atoms
					then function(atom: any)
						if atom then
							hovered_atom = atom
						end
						return true
					end
					else nil,
				on_drag = if props.atoms
					then function()
						if not hovered_atom then
							return nil
						end
						local el = field:peek()
						if el then
							local a, b = el:selection_bytes()
							if a ~= nil and b ~= nil then
								drag_restore_sel = { a, b }
							end
						end
						return {
							kind = "composer_atom",
							id = hovered_atom.id,
							data = hovered_atom.data,
							style = hovered_atom.style,
						}
					end
					else nil,
				drag_preview = if props.atoms
					then function(payload: any): Node
						return ComposerAtoms.chip_preview(if type(payload) == "table" then payload.data else nil)
					end
					else nil,
				drag_preview_anchor = if props.atoms then { 0.5, 0.5 } else nil,
				drag_preview_offset = if props.atoms then { 0, -4 } else nil,
				on_drag_end = if props.atoms
					then function(_payload: any, accepted: boolean?)
						local sel = drag_restore_sel
						drag_restore_sel = nil
						if not accepted and sel then
							local el = field:peek()
							if el then
								el:set_selection_bytes(sel[1], sel[2])
							end
						end
					end
					else nil,
				drop_when = if props.atoms then accepts_chip_drop else nil,
				on_drag_over = if props.atoms then on_chip_drag_over else nil,
				on_drag_leave = if props.atoms then on_chip_drag_leave else nil,
				on_drop = if props.atoms then on_chip_drop else nil,
				label = locale.t("ds.composer.message"),
				placeholder = placeholder,
				-- Said to a reader; drawn by the text beside the caret below.
				placeholder_color = "#00000000",
				read_only = disabled,
				absolute = true,
				left = 0,
				top = 0,
				w = function(): Length
					return editor_width:get()
				end,
				h = function(): number
					return editor_height:get()
				end,
				px = 0,
				py = 0,
				border = 0,
				rounded = 0,
				bg = "#00000000",
				focus = { border = 0, outline = 0 },
				wrap = true,
				text_size = "$wavex.composer.text",
				line_height = "$wavex.composer.line",
				color = "$text.primary",
				caret_color = "$wavex.composer.caret",
				caret_width = ui.theme.get("wavex.composer.caret_width"),
				highlight = mentions.highlight,
				active_descendant = m.descendant,
				on_caret = if spoken
					then function(line, column, anchor, focus)
						m.on_caret(line, column, anchor, focus)
						spoken.on_caret()
					end
					else m.on_caret,
				on_change = if spoken then spoken.on_change else nil,
				on_focus = function()
					if not typing_here:peek() then
						typing_here:set(true)
					end
					m.on_focus(true)
					if spoken and spoken.on_focus then
						spoken.on_focus()
					end
				end,
				on_blur = function()
					if typing_here:peek() then
						typing_here:set(false)
					end
					m.on_focus(false)
					if spoken and spoken.on_blur then
						spoken.on_blur()
					end
				end,
				on_key_up = if spoken then spoken.on_key_up else nil,
				on_paste = function(e)
					-- Words only: a file or a picture on the clipboard is left there.
					if plain() and (e.text == nil or (e.files and #e.files > 0)) then
						return e.text == nil
					end
					if e.files and #e.files > 0 and props.on_files then
						props.on_files(e.files)
						return true
					end
					if e.text and props.on_paste_text then
						return props.on_paste_text(e.text)
					end
					if e.text == nil and props.on_paste_image then
						return props.on_paste_image()
					end
					return false
				end,
				on_key = function(e)
					if spoken and spoken.on_key and spoken.on_key(e) then
						return true
					end
					if dictating() and e.key == "Escape" then
						if props.on_cancel_dictation then
							props.on_cancel_dictation()
						end
						return true
					end
						if props.on_key and not has_text() and props.on_key(e) then
						return true
					end
					if m.keys(e) then
						return true
					end
					-- An approval's own keys, while nothing is typed under it: ⌘/Ctrl+Enter allows once, Escape denies (shown on its buttons).
					if approval() ~= nil and not has_text() then
						if e.key == "Enter" and e.cmd and not e.shift and not e.alt then
							if props.on_approve then
								props.on_approve("once")
							end
							return true
						elseif e.key == "Escape" and not e.shift and not e.cmd and not e.alt and props.on_deny then
							props.on_deny()
							return true
						end
					end
					-- A plan's own key: ⌘/Ctrl+Enter approves it while nothing is typed under it.
					if plan() ~= nil and not has_text() and e.key == "Enter" and e.cmd and not e.shift and not e.alt then
						if props.on_plan then
							props.on_plan("approve", nil)
						end
						return true
					end
					local q = question()
					-- The card's keys while nothing is typed: ↑↓ walk the options, Space picks, ←→ go to another question; ⌘/Ctrl+Enter sends every kept answer.
					if q and q.card then
						local plainly = not e.shift and not e.cmd and not e.ctrl and not e.alt
						if e.key == "Enter" and e.cmd and not e.shift and not e.alt then
							if props.on_send_all then
								props.on_send_all(collected())
								value:set("")
							end
							return true
						end
						if plainly and not has_text() then
							local n = #q.options
							if (e.key == "ArrowDown" or e.key == "ArrowUp") and n > 0 then
								local at = option_at:peek()
								if e.key == "ArrowDown" then
									at = if at >= n then 1 else at + 1
								else
									at = if at <= 1 then n else at - 1
								end
								option_at:set(at)
								return true
							elseif e.key == " " and option_at:peek() > 0 then
								local o = q.options[option_at:peek()]
								if o and props.on_pick then
									props.on_pick(o.value)
								end
								return true
							elseif (e.key == "ArrowLeft" or e.key == "ArrowRight") and (q.pages or 1) > 1 and props.on_step then
								props.on_step(if e.key == "ArrowLeft" then -1 else 1, collected())
								value:set("")
								return true
							end
						end
					end
					if q then
						local d = string.match(e.key, "^(%d)$")
						if d and not has_text() and not e.cmd and not e.ctrl and not e.alt then
							local o = q.options[tonumber(d) :: number]
							if o and props.on_pick then
								props.on_pick(o.value)
							end
							return true
						end
						if e.key == "Escape" then
							if not q.card and (q.page or 1) > 1 and props.on_back then
								props.on_back()
							elseif not can_answer() and props.on_close_question then
								props.on_close_question()
							end
							return true
						end
					end
					if e.key == "Escape" and not e.shift and not e.cmd and not e.alt then
						if props.on_escape and props.on_escape() then
							return true
						end
						local el = field:peek()
						if el then
							el:blur()
							return true
						end
						return false
					end
					if
						(e.key == "ArrowUp" or e.key == "ArrowDown")
						and props.on_history
						and not (e.shift or e.cmd or e.ctrl or e.alt)
						and not q
						and not dictating()
						and props.on_history(if e.key == "ArrowUp" then -1 else 1)
					then
						return true
					end
					-- While the agent works, the keys of the ways to send that the send key doesn't take: steer, queue, interrupt.
					if running and running:get() and props.send_how and not asking() and (has_text() or has_cargo()) then
						local how = props.send_how(e)
						if how and how ~= (if props.send_default then props.send_default() else "queue") then
							deliver(false, how)
							return true
						end
					end
					local mod_sends = props.send_with ~= nil and props.send_with() == "mod_enter"
					if e.key == "Enter" and e.cmd and (e.shift == true) == mod_sends and props.send_aside ~= nil and props.send_aside() then
						deliver(true)
						return true
					end
					local enter_breaks = mod_sends and not e.cmd
					if e.key == "Enter" and not e.shift and not enter_breaks then
						if e.cmd and not has_text() and not has_cargo() and props.queue and props.on_queue_send then
							local list = props.queue:peek()
							local newest = list[#list]
							if newest then
								props.on_queue_send(newest.id)
								return true
							end
						end
						if stopping() then
							return true
						end
						send()
						return true
					end
					if e.key == "Enter" and (e.shift or enter_breaks) then
						local el = field:peek()
						if el then
							local a, b = el:selection_bytes()
							local from, to, text = nil, nil, nil
							if a and b then
								from, to, text = markdown.newline(value:peek(), a, b)
							end
							if from and to and text then
								el:set_selection_bytes(from, to)
								el:replace_selection(text)
								return true
							end
						end
					end
					return false
				end,
			}, { takes_paste = props.on_paste_image ~= nil or props.on_files ~= nil })),
			-- The placeholder starts past the caret, so the caret stands before its first letter and not on it.
			ui.show(function(): boolean
				return Draft.size(value) == 0
			end, ui.text {
				placeholder,
				id = "composer-placeholder",
				absolute = true,
				left = function(): number
					local w = ui.theme.get("wavex.composer.caret_width")
					return ui.raw((if type(w) == "number" then w else 2) + 2, "the caret's width and a hair")
				end,
				top = 0,
				right = 0,
				pointer_events = "none",
				aria_hidden = true,
				truncate = true,
				text_size = "$wavex.composer.text",
				line_height = "$wavex.composer.line",
				color = "$text.tertiary",
			}),
			-- The mention menu's mark, over the text from its top left, where the mention being typed begins.
			ui.div {
				absolute = true,
				left = 0,
				top = 0,
				right = 0,
				bottom = 0,
				pointer_events = "none",
				ui.popover(m.popover()),
			},
		},
		ui.div {
			absolute = true,
			left = presented(function(g) return g.controls.leading.left end),
			bottom = presented(function(g) return g.controls.leading.bottom end),
			ui.show(function()
				return not asking() and not plain()
			end, attach),
		},
		voice_track(),
		ui.row {
			on_resize = measure(trailing_seen, "w"),
			absolute = true,
			right = presented(function(g) return g.controls.trailing.right end),
			bottom = presented(function(g) return g.controls.trailing.bottom end),
			h = presented(function(g) return g.controls.trailing.height end),
			items = "center",
			gap = "$space.2",
			ui.show(asking, ask_controls()),
			ui.show(function()
				return not asking()
			end, ui.row {
				items = "center",
				gap = "$space.2",
				if spoken then spoken.mic() else mic,
				ui.show(stopping, stop_button),
				if ways
					then ui.show(function(): boolean
						return running ~= nil and running:get() and not stopping() and not disabled()
					end, ways)
					else nil,
				ui.show(function()
					return not stopping()
				end, send_button),
			}),
		},
		if props.drop_overlay ~= false
			then DropOverlay {
				shown = function(): boolean
					return dropping:get()
				end,
			}
			else nil,
	}

	local footer: Node? = nil
	local footer_on_tray: (() -> boolean)? = nil
	do
		local left: { Child } = {}
		local over_art = props.over_art
		local function on_tray(): boolean
			return over_art ~= nil and over_art()
		end
		footer_on_tray = on_tray
		if access then
			table.insert(left, ui.div { on_resize = measure(access_w, "w"), shrink = 0, hook = false, hidden = plain, access })
		end
		if props.branch then
			local checkout = props.checkout
			local picker_corridor = if checkout or props.device or props.project then Menu.corridor() else nil
			local function head_node(): Node?
				return if picker_corridor
					then work_in(
						picker_corridor,
						props.project,
						props.projects :: any,
						props.on_new_project,
						checkout,
						props.device,
						props.devices :: any,
						props.reach,
						props.reach_default,
						props.carry,
						props.can_carry,
						props.on_fix_device
					)
					else nil
			end
			local project = props.project
			local function in_project(): boolean
				return project == nil or project:get() ~= NO_PROJECT
			end
			local function chosen_project(): Project?
				if not project or not props.projects or not in_project() then
					return nil
				end
				local v = project:get()
				for _, pr in list_of(props.projects) :: { Project } do
					if pr.value == v then
						return pr
					end
				end
				return nil
			end
			local branch_state = props.branch :: State<string?>
			local function branch_name(): string
				local v = branch_state:get()
				for _, item in list_of(props.branches) :: { Dropdown.Item } do
					if item.value == v then
						return item.label
					end
				end
				return v or locale.s("ds.composer.branch.no_ref")
			end
			local function runs_in(): Icon.Name?
				local on = device_of(props.device, props.devices)
				if on and (on.cloud or on.box) then
					return machine_icon(on)
				end
				local chosen = chosen_project()
				if chosen and chosen.plain then
					return nil
				end
				return if checkout and checkout:get() == "local" then nil else "worktree"
			end
			local function folded(): boolean
				return left_fold(fold:get()) >= 3
			end
			local function chosen_device(): string?
				local d = device_of(props.device, props.devices)
				return if d then d.short or d.label else nil
			end
			local function chip(menu: Dropdown.Menu, label: Message | () -> string, place: Place): Node
				return ui.button {
					label = label :: any,
					h = CHIP_H,
					px = "$wavex.space.tight",
					gap = "$wavex.space.tight",
					items = "center",
					min_w = 0,
					rounded = CHIP_RADIUS,
					text_size = "$font.size.sm",
					weight = "$font.weight.medium",
					bg = function(): string
						return if menu.open:get() then "$hover" else "#00000000"
					end,
					color = "$text.tertiary",
					hover = { bg = "$hover", color = "$text.secondary" },
					active = { bg = "$pressed", color = "$text.secondary" },
					on_click = menu.toggle,
					table.unpack(place_line(place)),
				}
			end
			local picker = Dropdown {
				value = props.branch,
				label = locale.t("ds.composer.branch.label") :: any,
				search = locale.s("ds.composer.branch.search"),
				items = (props.branches or {}) :: any,
				empty = props.branches_empty,
				list_when = in_project,
				width = 280,
				corridor = picker_corridor,
				head = head_node(),
				trigger = function(menu: Dropdown.Menu): Node
					return chip(menu, locale.t("ds.composer.branch.label"), {
						device = chosen_device,
						project = chosen_project,
						in_project = in_project,
						branch = branch_name,
						glyph = runs_in,
						folded = folded,
						on_measures = place_measures,
					})
				end,
			}
			local fixed = props.branch_fixed
			local static_corridor = if fixed then Menu.corridor() else nil
			local static: Node? = if fixed and static_corridor
				then Dropdown {
					value = ui.use_state(nil :: string?),
					label = locale.t("ds.composer.branch.label") :: any,
					items = {},
					search = false,
					list_when = function(): boolean
						return false
					end,
					width = 280,
					corridor = static_corridor,
					head = fixed_work_in(static_corridor, fixed, props.on_reach),
					actions = props.place_actions,
					trigger = function(menu: Dropdown.Menu): Node
						return chip(menu, function(): string
							local f = fixed()
							return locale.s("ds.composer.branch.fixed", { name = if f and f.name then f.name else "" })
						end, {
							device = function(): string?
								local f = fixed()
								return if f then f.device else nil
							end,
							project = function(): Project?
								local f = fixed()
								if f and f.project then
									return { value = f.project, label = f.project, hue = f.hue, src = f.src, emoji = f.emoji }
								end
								return nil
							end,
							in_project = function(): boolean
								return true
							end,
							branch = function(): string
								local f = fixed()
								-- A session whose branch isn't known says nothing of it rather than a word that means nothing.
								return if f and f.name then f.name else ""
							end,
							glyph = function(): Icon.Name?
								local f = fixed()
								if f and (f.cloud or f.box) then
									return machine_icon(f)
								end
								return if f and f.worktree then "worktree" else nil
							end,
							folded = folded,
							on_measures = place_measures,
						})
					end,
				}
				else nil
			table.insert(
				left,
				ui.row {
					on_resize = measure(where_w, "w"),
					min_w = 0,
					hidden = plain,
					if static
						then ui.show(function(): boolean
							return (fixed :: any)() ~= nil
						end, static, picker)
						else picker,
				}
			)
		end
		footer = ui.row {
			id = props.toolbar_id,
			on_resize = measure(footer_w, "w"),
			relative = true,
			h = 24,
			mt = function(): any
				return if on_tray() then `${TRAY_GAP}` else "$space.2"
			end :: any,
			mb = function(): any
				return if on_tray() then `${TRAY_GAP}` else 0
			end :: any,
			px = function(): any
				return if on_tray() then ui.raw(view_geometry:get().tray_inset, "the pill's controls' inset") else 0
			end :: any,
			-- Under the field its chips' words stand on the field's own edges, as the transcript's do above it; their washes hang past.
			mx = function(): any
				return if on_tray() then 0 else ui.raw(-6, "a chip's inset ($wavex.space.tight): its glyph on the field's edge")
			end :: any,
			items = "center",
			gap = "$space.1",
			ui.div {
				absolute = true,
				left = 0,
				right = 0,
				top = 0,
				bottom = 0,
				focus_on_press = false,
				on_press = to_draft,
			},
			ui.row {
				hook = "chat.composer.toolbar.start",
				pointer_events = "none",
				gap = "$space.1",
				items = "center",
				min_w = 0,
				grow = 1,
				overflow = "hidden",
				table.unpack(left),
			},
			ui.row {
				hook = "chat.composer.toolbar.end",
				pointer_events = "none",
				on_resize = measure(right_w, "w"),
				items = "center",
				shrink = 0,
				ui.row { on_resize = measure(model_w, "w"), items = "center", shrink = 0, hidden = plain, model },
				if props.usage
					then ui.show(function(): boolean
						local u = (props.usage :: () -> Usage?)()
						return u ~= nil and u.window ~= nil and u.window > 0
					end, ring(0, props.usage, side))
					elseif props.context then ring(props.context, nil, side)
					else nil,
			},
		}
	end

	local trays: Node? = nil
	local tray_pill: Node? = nil
	local NOTICE = "\0notice"
	local alerts: any = props.alerts
	if props.notice then
		local notice = props.notice
		alerts = ui.computed(function(): { dock.Alert }
			local out: { dock.Alert } = {}
			local n = notice:get()
			if n then
				local tone: dock.AlertTone = if n.tone == "danger" then "danger" elseif n.tone == "warning" then "warning" else "info"
				table.insert(out, {
					id = NOTICE,
					tone = tone,
					title = n.text,
					action = n.action,
					spinner = n.spinner,
					dismissable = n.dismissable == true,
					quiet = n.quiet == true,
				})
			end
			if props.alerts then
				for _, x in props.alerts:get() do
					table.insert(out, x)
				end
			end
			return out
		end)
	end
	if props.queue or props.todos or props.tasks or alerts then
		trays, tray_pill = dock.parts {
			queue = props.queue,
			can_steer = props.can_steer,
			turn_running = props.turn_running,
			on_queue_send = props.on_queue_send,
			on_queue_edit = props.on_queue_edit,
			on_queue_remove = props.on_queue_remove,
			on_queue_reorder = props.on_queue_reorder,
			on_queue_save = props.on_queue_save,
			on_queue_cancel = props.on_queue_cancel,
			todos = props.todos,
			live = function()
				return running ~= nil and running:get()
			end,
			on_dismiss_todos = props.on_dismiss_todos,
			tasks = props.tasks,
			on_stop_task = props.on_stop_task,
			on_stop_all = props.on_stop_all,
			on_open_task = props.on_open_task,
			on_answer_task = props.on_answer_task,
			task_detail = props.task_detail,
			open = props.tray,
			narrow = narrow,
			aside = props.aside,
			alerts = alerts,
			on_alert_action = function(id: string)
				if id == NOTICE then
					if props.on_notice_action then
						props.on_notice_action()
					end
				elseif props.on_alert_action then
					props.on_alert_action(id)
				end
			end,
			on_dismiss_alert = function(id: string)
				if id == NOTICE then
					if props.on_dismiss_notice then
						props.on_dismiss_notice()
					end
				elseif props.on_dismiss_alert then
					props.on_dismiss_alert(id)
				end
			end,
			on_pill_width = props.on_pill_width,
		}
	end

	local footer_size, deck_size, outer_size = ui.ref(), ui.ref(), ui.ref()
	local body = ui.column {
		w_full = true,
		relative = true,
		opacity = function(): number
			return if disabled() then (ui.theme.get("wavex.disabled") :: number?) or 0.4 else 1
		end,
		ui.presence(function(): string?
			return if footer_on_tray and footer_on_tray() then "tray" else nil
		end, function(): Node
			return ui.div {
				class = "composer-tray",
				absolute = true,
				left = 0,
				right = 0,
				bottom = 0,
				h = tray_h,
				pointer_events = "none",
				rounded = "$wavex.composer.tray.radius",
				rounded_tl = 0,
				rounded_tr = 0,
				bg = function(): string
					return if material.see_through() then "$wavex.composer.tint" else "$wavex.composer.solid"
				end,
				backdrop_blur = function(): number
					return if material.see_through() then 16 else 0
				end,
			}
		end, {
			absolute = true,
			left = 0,
			right = 0,
			bottom = 0,
			h = tray_h,
			pointer_events = "none",
			enter = { opacity = { 0, 1 }, duration = 220, ease = "out(3)" },
			exit = { opacity = 0, duration = 160 },
		}),
		ui.column {
			w_full = true,
			shrink = 0,
			relative = true,
			ui.div {
				id = "composer-card",
				absolute = true,
				left = 0,
				right = 0,
				top = 0,
				bottom = 0,
				pointer_events = "none",
				rounded = "$wavex.composer.radius",
				border = 1,
				border_color = function(): string
					return if typing_here:get() and not disabled() then "$border.strong" else "$wavex.composer.edge"
				end,
				bg = function()
					return if material.see_through() then "$wavex.composer.tint" else "$wavex.composer.solid"
				end,
				backdrop_blur = function()
					return if material.see_through() then 16 else 0
				end,
				shadow = function()
					return if material.see_through() then "$wavex.composer.rest" else "$wavex.composer.shadow"
				end,
			},
			ui.column {
				ref = deck_size,
				w_full = true,
				shrink = 0,
				trays,
				if props.banner then banner_row(props.banner, props.on_banner, props.on_dismiss_banner) else nil,
			},
			surface,
		},
		ui.column { ref = footer_size, w_full = true, shrink = 0, footer },
		if tray_pill
			then ui.row {
				absolute = true,
				left = 0,
				right = 0,
				justify = "center",
				top = ui.raw(-(dock.PILL_H + dock.PILL_GAP), "the pill's height and its gap over the composer"),
				h = dock.PILL_H,
				pointer_events = "none",
				tray_pill,
			}
			else nil,
	}

	if props.on_sizes then
		local on_sizes = props.on_sizes
		local rest = ui.computed(function(): number
			local _ = ui.theme.current:get()
			return Layout.calculate({
				width = pill_w:peek(), sample = nil, trailing_width = trailing_seen:get(),
				control_corner = control.nest("$wavex.composer.radius", Layout.BORDER),
				header_height = 0, header_gap = 0, expanded = read(props.expanded) == true,
				cargo = false, asking = false, dictating = false, multiline = false,
			}, false).height
		end)
		local ready = ui.computed(function(): boolean
			return settlement:get().status == "ready"
		end)
		local target_h = ui.computed(function(): number
			return target_geometry:get().height
		end)
		local last: Sizes? = nil
		ui.effect(function()
			local footer_h, deck_h, actual = footer_size.height, deck_size.height, outer_size.height
			local context = if props.snap then props.snap:get() else 0
			if footer_h == nil or deck_h == nil or not actual or actual <= 0 then
				return
			end
			local sizes: Sizes = { rest = rest:get() + footer_h + deck_h, target = target_h:get() + footer_h + deck_h,
				presented = actual, active = transition.active:get(), ready = ready:get(),
				settling = transition.settling:get(), context = context }
			local was = last
			if was and was.rest == sizes.rest and was.target == sizes.target and was.presented == sizes.presented
				and was.active == sizes.active and was.ready == sizes.ready and was.settling == sizes.settling
				and was.context == sizes.context then
				return
			end
			last = sizes
			on_sizes(sizes)
		end)
	end

	return ui.column {
		ref = outer_size,
		w_full = true,
		gap = 0,
		body,
		if cargo_lightbox then Lightbox.Host() else nil,
	}
end)
