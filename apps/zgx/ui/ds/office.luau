-- The office: one floor for everyone, a part of it per group, the chief's glass office at its head. The floor and everything that stands on it are drawn (ds/office_draw); over each desk floats its agent's card, a real node, so it can be pressed, read and focused. Floor and cards sit in one box, and moving or zooming that box is the camera. What is handed over flies from desk to desk as a small mark.

local Button = require("@self/button")
local Draw = require("@self/office_draw")
local EmptyState = require("@self/empty_state")
local Icon = require("@self/icon")
local IconButton = require("@self/icon_button")
local Motion = require("@self/motion")
local Plan = require("@self/office_plan")
local Seat = require("@self/agent_seat")
local Status = require("@self/status")
local Surface = require("@self/surface")
local Text = require("@self/text")
local locale = require("@self/locale")

local M = {}

export type Person = {
	id: string,
	name: string,
	-- The group it sits with; none, or one the office doesn't have, is the part for agents in no group.
	group: string?,
	chief: boolean?,
	hue: string?,
	emoji: string?,
	image: string?,
	status: Status.Kind,
	-- How it is doing in the page's own words, read after its name.
	words: string?,
	-- The same, short, as its card shows it.
	pill: string?,
	-- What it is for: its role.
	line: string?,
	-- What it is on now.
	task: string?,
	-- How much of its work is done, from 0 to 1.
	progress: number?,
	needs: number?,
	call: Seat.Call?,
}
export type Group = { id: string, name: string, hue: string? }
-- Something that just happened: a task handed to `to` (by `from`, or by the person when there is none), or `to` now needing the person or having finished.
export type Signal = { kind: "handoff" | "needs" | "done", to: string, from: string? }
-- What to show next: the stage plays `list` each time `seq` changes.
export type Signals = { seq: number, list: { Signal } }
export type View = Plan.View

export type Props = {
	people: () -> { Person },
	groups: () -> { Group },
	-- The camera, for a page that keeps it; the stage's own without one.
	view: State<View>?,
	signals: State<Signals>?,
	on_open: (id: string) -> (),
	on_call: ((id: string) -> ())?,
	call_label: ((name: string) -> string)?,
	-- How a card says that `n` things wait for the person; a bare count without it.
	needs_words: ((n: number) -> string)?,
	-- An agent's own picture, in place of the tile drawn from its name.
	face: ((id: string, size: number) -> Node)?,
	-- Whether the office is drawn for a dark room; the theme's without it.
	dark: (() -> boolean)?,
	-- What the page puts along the floor's foot, beside the camera's controls.
	bar: Node?,
	empty: { title: string | Message | () -> string, body: (string | Message | () -> string)? }?,
	id: string?,
	h: Length?,
}

M.FIRST = { x = 0, y = 0, scale = 1, fitted = true } :: View

-- How far above the middle of a desk's tile a mark lands: on the desk.
local LIFT = 30
local MARK = 22
-- How far a ring stands out around the card it rings.
local RING = 6
local RING_MS = 820
local PAN = 80

type Placed = Person & { x: number, y: number }
type Label = { key: string, kind: string, x: number, y: number, name: string, hue: string?, count: number, needs: number }
type Fly = { n: number, kind: string, x: number, y: number, d: string?, ms: number }

local function same(a: View, b: View): boolean
	return a.x == b.x and a.y == b.y and a.scale == b.scale and a.fitted == b.fitted
end

-- Whether the theme is a dark one, by how light its text is.
function M.dark_theme(): boolean
	local _ = ui.theme.current:get()
	local v = ui.theme.get("text.primary")
	local r, g, b = string.match(if type(v) == "string" then v else "", "^#(%x%x)(%x%x)(%x%x)")
	if not r then
		return true
	end
	return 0.2126 * (tonumber(r, 16) :: number) + 0.7152 * (tonumber(g, 16) :: number) + 0.0722 * (tonumber(b, 16) :: number) > 128
end

M.Office = ui.component(function(props: Props): Node
	local size = ui.use_state({ w = 0, h = 0 })
	local view: State<View> = props.view or ui.use_state(table.clone(M.FIRST))
	local dragging = ui.use_state(false)
	local flying = ui.use_state({} :: { Fly })
	-- What the bar along the floor's foot takes from the room the floor is fitted into.
	local FOOT = if props.bar then 28 else 0
	local function dark(): boolean
		return if props.dark then props.dark() else M.dark_theme()
	end

	-- The floor is set out again only when who sits where changes: a status changing draws no floor.
	local shape, kept = "", nil :: Plan.Plan?
	local plan = ui.computed(function(): Plan.Plan
		local groups, people = props.groups(), props.people()
		local parts: { string } = {}
		for _, g in groups do
			table.insert(parts, `{g.id}\1{g.hue or ""}`)
		end
		table.insert(parts, "\2")
		for _, p in people do
			table.insert(parts, `{p.id}\1{p.group or ""}\1{if p.chief then 1 else 0}`)
		end
		local now = table.concat(parts, "\3")
		local last = kept
		if last and now == shape then
			return last
		end
		local made = Plan.arrange(groups :: any, people :: any)
		shape, kept = now, made
		return made
	end)
	local function bounds(): Plan.Rect
		return plan:get().bounds
	end

	-- Each desk in its part's colour, or in its agent's own where the part has none: the furniture is drawn again only when that changes.
	local scene_key, scene_kept = "", nil :: Draw.Scene?
	local scene = ui.computed(function(): Draw.Scene
		local p = plan:get()
		local hues: { [string]: string? } = {}
		for _, g in props.groups() do
			hues[g.id] = g.hue
		end
		local own: { [string]: string? } = {}
		local key: { string } = { tostring(p) }
		for _, person in props.people() do
			local hue = (if person.group then hues[person.group] else nil) or person.hue
			own[person.id] = hue
			table.insert(key, `{person.id}\1{hue or ""}`)
		end
		local now = table.concat(key, "\3")
		local last = scene_kept
		if last and now == scene_key then
			return last
		end
		local desks: { Draw.Desk } = {}
		for _, s in p.seats do
			table.insert(desks, { id = s.id, i = s.i, j = s.j, hue = own[s.id], chief = s.area == Plan.CHIEF })
		end
		local rooms: { Draw.Room } = {}
		for _, a in p.areas do
			table.insert(rooms, { key = a.key, kind = a.kind, i = a.i, j = a.j, cols = a.cols, rows = a.rows, hue = a.hue, also = a.also })
		end
		local made: Draw.Scene = { desks = desks, rooms = rooms, grid = p.grid, bounds = p.ground, island = p.island, free = p.free, glass = p.glass }
		scene_key, scene_kept = now, made
		return made
	end)

	local seats = ui.computed(function(): { Placed }
		local p = plan:get()
		local by: { [string]: Person } = {}
		for _, person in props.people() do
			by[person.id] = person
		end
		local out: { Placed } = {}
		-- In the floor's own order, which is the order Tab walks: the chief, then each part's desks.
		for _, s in p.seats do
			local person = by[s.id]
			if person then
				local placed = table.clone(person) :: any
				-- Where its card floats, from the corner of everything shown.
				local card = p.cards[s.id]
				placed.x, placed.y = card.x - p.bounds.x, card.y - p.bounds.y
				table.insert(out, placed)
			end
		end
		return out
	end)
	-- What each desk's screens show: how its agent is doing.
	local lit = ui.computed(function(): { Draw.Lit }
		local s = scene:get()
		local status: { [string]: string } = {}
		for _, person in props.people() do
			status[person.id] = person.status
		end
		local out: { Draw.Lit } = {}
		for _, d in s.desks do
			table.insert(out, { desk = d, status = status[d.id] or "idle" })
		end
		return out
	end)
	-- On an island, the light each card gives and the thread to its desk: drawn again only with the furniture.
	local halos = ui.computed(function(): { Draw.Halo }
		local s, p = scene:get(), plan:peek()
		local out: { Draw.Halo } = {}
		if not p.island then
			return out
		end
		for _, d in s.desks do
			local seat, card = p.at[d.id], p.cards[d.id]
			if seat and card then
				local box = Plan.workplace(seat.x, seat.y, p.scale)
				local tx = if card.x + card.w <= box.x then box.x + box.w * 0.18 elseif card.x >= box.x + box.w then box.x + box.w * 0.82 else seat.x
				table.insert(out, {
					x = card.x - p.bounds.x,
					y = card.y - p.bounds.y,
					w = card.w,
					h = card.h,
					hue = if d.chief then "violet" else d.hue,
					to = if d.chief then nil else { x = tx - p.bounds.x, y = seat.y - box.h * 0.3 - p.bounds.y },
				})
			end
		end
		return out
	end)
	local labels = ui.computed(function(): { Label }
		local p = plan:get()
		local names: { [string]: string } = {}
		for _, g in props.groups() do
			names[g.id] = g.name
		end
		local waiting: { [string]: number } = {}
		for _, person in props.people() do
			local s = p.at[person.id]
			if s and (person.needs or 0) > 0 then
				waiting[s.area] = (waiting[s.area] or 0) + (person.needs or 0)
			end
		end
		local out: { Label } = {}
		for _, a in p.areas do
			local tag = p.tags[a.key] or Plan.tag_at(a)
			table.insert(out, {
				key = a.key,
				kind = a.kind,
				x = tag.x - p.bounds.x,
				y = tag.y - p.bounds.y,
				name = if a.kind == "head" then locale.s("ds.office.chief") elseif a.kind == "loose" then locale.s("ds.office.ungrouped") else names[a.key] or "",
				hue = a.hue,
				count = a.count,
				needs = waiting[a.key] or 0,
			})
		end
		return out
	end)
	local function empty(): boolean
		return #props.people() == 0
	end

	-- The camera follows the whole floor until the person moves it; after that it only stays where the floor is.
	ui.effect(function()
		local s, b = size:get(), bounds()
		if s.w <= 0 or s.h <= 0 then
			return
		end
		local v = view:peek()
		-- Everything shown is every desk with its card and every part's name: the floor around them may run past the edge.
		local to = if v.fitted then Plan.fit(plan:get().content, s.w, s.h - FOOT) else Plan.clamp(v, b, s.w, s.h)
		if not same(to, v) then
			view:set(to)
		end
	end)

	-- A move the camera eases through shows on its way from where it was (`origin`) to the view, by `glide`: a number the engine runs itself, so no script writes a frame of it.
	local glide = ui.use_state(1)
	local origin: View? = nil
	local moving: any = nil
	local function between(v: View, t: number): View
		local o = origin
		if not o or t >= 1 then
			return v
		end
		return { x = o.x + (v.x - o.x) * t, y = o.y + (v.y - o.y) * t, scale = o.scale + (v.scale - o.scale) * t, fitted = v.fitted }
	end
	-- What shows now, which on the way is not yet the view.
	local function seen(): View
		return between(view:get(), glide:get())
	end
	local function at(): View
		return between(view:peek(), glide:peek())
	end
	local function go(to: View, eased: boolean?)
		local from = at()
		if moving then
			moving:cancel()
			moving = nil
		end
		if not eased or Motion.reduced_now() or same(from, to) then
			origin = nil
			glide:set(1)
		else
			origin = from
			glide:set(0)
			moving = anime.animate(glide, {
				value = 1,
				duration = Motion.SNAPPY.zoom,
				ease = Motion.SNAPPY.ease,
				onComplete = function()
					moving = nil
					origin = nil
				end,
			})
		end
		if not same(view:peek(), to) then
			view:set(to)
		end
	end
	-- Stops a move where it is, for a hand that takes the floor.
	local function settle()
		if origin then
			local v = at()
			go({ x = v.x, y = v.y, scale = v.scale, fitted = false })
		end
	end
	local function room(): (Plan.Rect, number, number)
		local s = size:peek()
		return plan:peek().bounds, s.w, s.h
	end
	local function zoom_by(factor: number, px: number?, py: number?, eased: boolean?)
		local b, w, h = room()
		-- A step runs on from where the last one is heading; a wheel from what is under it now.
		go(Plan.zoom_at(if eased then view:peek() else at(), factor, px or w / 2, py or h / 2, b, w, h), eased)
	end
	local function step(dir: number)
		local b, w, h = room()
		local lo, hi = Plan.limits(b, w, h)
		local v = view:peek()
		zoom_by(Plan.step(v.scale, dir, lo, hi) / v.scale, nil, nil, true)
	end
	local function pan(dx: number, dy: number, eased: boolean?)
		local b, w, h = room()
		go(Plan.pan(view:peek(), dx, dy, b, w, h), eased)
	end
	local function fit()
		local _, w, h = room()
		go(Plan.fit(plan:peek().content, w, h - FOOT), true)
	end

	-- A press that lands on a seat focuses it; the view doesn't move under a pointer that is about to let go.
	local pressed_at = -math.huge
	local function reveal(id: string)
		ui.after(0, function()
			if ui.now() - pressed_at < 500 then
				return
			end
			local p = plan:peek()
			local s = p.at[id]
			if not s then
				return
			end
			local b, w, h = room()
			-- The card and its desk, in the floor's own points, which is where the view places them.
			local card = p.cards[id]
			local desk = Plan.workplace(s.x, s.y, p.scale)
			local x0, y0 = math.min(card.x, desk.x), math.min(card.y, desk.y)
			local at = { x = x0, y = y0, w = math.max(card.x + card.w, desk.x + desk.w) - x0, h = math.max(card.y + card.h, desk.y + desk.h) - y0 }
			-- Where the two don't fit the view together, the card, which holds the focus, comes first.
			local z = view:peek().scale
			if at.w * z > w - Plan.PAD or at.h * z > h - Plan.PAD then
				at = card
			end
			go(Plan.reveal(view:peek(), at, b, w, h), true)
		end)
	end

	-- What flies and what rings. Each is one node that takes no pointer and no focus, and goes when its time is up.
	local count = 0
	local function launch(list: { Signal })
		local p = plan:peek()
		local now = table.clone(flying:peek())
		local added = false
		for _, s in list do
			local to = p.at[s.to]
			if #now >= Plan.MOST then
				break
			elseif to then
				local goal = { x = to.x - p.bounds.x, y = to.y - LIFT * p.scale - p.bounds.y }
				local card = p.cards[s.to]
				count += 1
				local fly: Fly
				if s.kind == "handoff" then
					local from_seat = if s.from then p.at[s.from] else nil
					local from = if from_seat
						then { x = from_seat.x - p.bounds.x, y = from_seat.y - LIFT * p.scale - p.bounds.y }
						else Plan.entry({ x = 0, y = 0, w = p.bounds.w, h = p.bounds.h }, goal)
					local a = { x = from.x - MARK / 2, y = from.y - MARK / 2 }
					local z = { x = goal.x - MARK / 2, y = goal.y - MARK / 2 }
					fly = { n = count, kind = s.kind, x = 0, y = 0, d = Plan.arc(a, z), ms = math.floor(Plan.flight_ms(a, z)) }
				else
					fly = { n = count, kind = s.kind, x = card.x - p.bounds.x - RING, y = card.y - p.bounds.y - RING, ms = RING_MS }
				end
				table.insert(now, fly)
				added = true
				local n = fly.n
				ui.after(fly.ms + 120, function()
					local left: { Fly } = {}
					for _, f in flying:peek() do
						if f.n ~= n then
							table.insert(left, f)
						end
					end
					flying:set(left)
				end)
			end
		end
		if added then
			flying:set(now)
		end
	end
	local signals = props.signals
	if signals then
		local seen = signals:peek().seq
		ui.effect(function()
			local s = signals:get()
			if s.seq == seen then
				return
			end
			seen = s.seq
			-- With motion reduced nothing flies and nothing rings: the seat's own dot and count say it.
			if not Motion.reduced_now() then
				launch(s.list)
			end
		end)
	end

	local function mark(fly: Fly): Node
		if fly.kind == "handoff" then
			local path = anime.svg.createMotionPath(fly.d or "M0 0")
			local rest = math.max(1, fly.ms - 300)
			return ui.div {
				class = "office-mark",
				absolute = true,
				left = 0,
				top = 0,
				w = MARK,
				h = MARK,
				opacity = 0,
				items = "center",
				justify = "center",
				rounded = "$radius.md",
				bg = "$surface.overlay",
				border = 1,
				border_color = "$border",
				shadow = "$shadow.sm",
				color = "$accent",
				pointer_events = "none",
				aria_hidden = true,
				on_mount = function(el: Element)
					anime.animate(el, {
						x = path.translateX,
						y = path.translateY,
						opacity = { { to = 1, duration = 140, ease = "linear" }, { to = 1, duration = rest }, { to = 0, duration = 160, ease = "linear" } },
						duration = fly.ms,
						ease = "inOut(2)",
					})
				end,
				Icon { name = "checklist", size = 12 },
			}
		end
		-- A ring around the card of the agent that now needs the person, or finished.
		return ui.div {
			class = "office-ring",
			absolute = true,
			left = fly.x,
			top = fly.y,
			w = Seat.W + 2 * RING,
			h = Seat.H + 2 * RING,
			opacity = 0,
			rounded = "$radius.xl",
			border = 2,
			border_color = if fly.kind == "needs" then "$wavex.status.input" else "$wavex.status.done",
			pointer_events = "none",
			aria_hidden = true,
			on_mount = function(el: Element)
				anime.animate(el, { scale = { 0.96, 1.12 }, opacity = { 0.7, 0 }, duration = fly.ms, ease = "out(3)" })
			end,
		}
	end

	local function seat(_p: Placed, _i: number, now: State<Placed>): Node
		local id = now:peek().id
		return ui.div {
			absolute = true,
			left = function(): number
				return now:get().x
			end,
			top = function(): number
				return now:get().y
			end,
			w = Seat.W,
			h = Seat.H,
			Seat.Seat {
				name = function(): string
					return now:get().name
				end,
				face = if props.face then props.face(id, Seat.FACE) else nil,
				hue = function(): string?
					return now:get().hue
				end,
				ink = function(): string?
					for _, d in scene:get().desks do
						if d.id == id then
							return d.hue
						end
					end
					return nil
				end,
				emoji = function(): string?
					return now:get().emoji
				end,
				image = function(): string?
					return now:get().image
				end,
				chief = function(): boolean
					return now:get().chief == true
				end,
				status = function(): Status.Kind
					return now:get().status
				end,
				words = function(): string
					local p = now:get()
					return p.words or Seat.words(p.status)
				end,
				pill = function(): string
					local p = now:get()
					return p.pill or Status.KINDS[p.status].label
				end,
				line = function(): string
					return now:get().line or ""
				end,
				task = function(): string
					return now:get().task or ""
				end,
				progress = function(): number?
					return now:get().progress
				end,
				needs = function(): number
					return now:get().needs or 0
				end,
				needs_words = props.needs_words,
				call = function(): Seat.Call
					return now:get().call or "none"
				end,
				call_label = if props.call_label
					then function(): string
						return (props.call_label :: (string) -> string)(now:get().name)
					end
					else nil,
				on_open = function()
					props.on_open(id)
				end,
				on_call = if props.on_call
					then function()
						(props.on_call :: (string) -> ())(id)
					end
					else nil,
				on_focus = function()
					reveal(id)
				end,
			},
		}
	end

	-- A part's name on a tag over its first desk: its colour, its name, how many sit there and how much of theirs waits for the person.
	local function label(_l: Label, _i: number, now: State<Label>): Node
		return ui.row {
			absolute = true,
			left = function(): number
				return now:get().x
			end,
			top = function(): number
				return now:get().y
			end,
			w = Seat.W,
			h = Plan.TAG_H,
			items = "center",
			ui.row {
				class = "office-part",
				items = "center",
				gap = "$space.2",
				h_full = true,
				px = "$space.2",
				max_w = Seat.W,
				rounded = "$radius.md",
				bg = "$popover.bg",
				border = 1,
				border_color = "$border",
				shadow = "$shadow.sm",
				ui.div {
					w = 8,
					h = 8,
					shrink = 0,
					rounded = "$radius.sm",
					aria_hidden = true,
					bg = function(): string
						local l = now:get()
						return if l.kind == "head" then "$accent" elseif l.hue then `$palette.{l.hue}.500` else "$text.tertiary"
					end,
				},
				Text {
					function(): string
						return now:get().name
					end,
					style = "label",
					tone = "secondary",
					weight = "$font.weight.semibold",
					truncate = true,
					literal = true,
				},
				ui.show(function(): boolean
					return now:get().kind ~= "head"
				end, Text {
					function(): string
						return locale.s("ds.office.count", { n = now:get().count })
					end,
					style = "label",
					tone = "tertiary",
					shrink = 0,
				}),
			},
		}
	end

	-- zgx gives a canvas its place in the tree only when a property of it is eased, and one without draws its tokens in the app's theme, whatever theme is set around it (zgx-asks/canvas-subtree-theme). An eased opacity that never changes gives it that place.
	local function held(at: number): any
		return ui.tween(ui.use_state(at))
	end
	local function world_w(): number
		return bounds().w
	end
	local function world_h(): number
		return bounds().h
	end
	-- The floor as drawn, before the plan scales it.
	local function ground_w(): number
		return plan:get().ground.w
	end
	local function ground_h(): number
		return plan:get().ground.h
	end

	local controls = Surface {
		kind = "raised",
		class = "office-controls",
		p = "$space.1",
		shrink = 0,
		pointer_events = "auto",
		ui.row {
			items = "center",
			gap = "$space.1",
			IconButton.IconButton {
				id = "office-zoom-out",
				icon = "minus",
				size = "sm",
				label = locale.t("ds.office.zoom_out"),
				on_click = function()
					step(-1)
				end,
			},
			ui.text {
				function(): string
					return `{math.floor(view:get().scale * 100 + 0.5)}%`
				end,
				id = "office-zoom",
				w = 40,
				align = "center",
				tabular = true,
				text_size = "$font.size.sm",
				color = "$text.secondary",
			},
			IconButton.IconButton {
				id = "office-zoom-in",
				icon = "plus",
				size = "sm",
				label = locale.t("ds.office.zoom_in"),
				on_click = function()
					step(1)
				end,
			},
			Button {
				locale.t("ds.office.fit") :: any,
				id = "office-fit",
				tone = "ghost",
				size = "sm",
				disabled = function(): boolean
					return view:get().fitted
				end,
				on_click = fit,
			},
		},
	}

	local drag: { x: number, y: number, vx: number, vy: number }? = nil
	return Surface {
		kind = "sunken",
		id = props.id,
		class = "office",
		w_full = true,
		grow = if props.h then nil else 1,
		min_h = 0,
		min_w = 0,
		h = props.h,
		relative = true,
		overflow = "hidden",
		role = "group",
		label = locale.t("ds.office.label"),
		focusable = true,
		on_resize = function(to: Size)
			size:set({ w = to.w, h = to.h })
		end,
		on_press = function()
			pressed_at = ui.now()
		end,
		on_wheel = function(e: WheelEvent): boolean?
			if empty() then
				return nil
			end
			zoom_by(math.clamp(math.exp(-e.dy * 0.0035), 0.8, 1.25), e.local_x, e.local_y)
			return true
		end,
		on_pinch = function(e: PinchEvent): boolean?
			if empty() then
				return nil
			end
			zoom_by(math.clamp(1 + e.scale, 0.5, 2), e.local_x, e.local_y)
			return true
		end,
		on_key = function(e: KeyEvent): boolean?
			if e.editing or e.cmd or e.ctrl or e.alt or empty() then
				return nil
			end
			if e.key == "ArrowLeft" then
				pan(PAN, 0, true)
			elseif e.key == "ArrowRight" then
				pan(-PAN, 0, true)
			elseif e.key == "ArrowUp" then
				pan(0, PAN, true)
			elseif e.key == "ArrowDown" then
				pan(0, -PAN, true)
			elseif e.key == "+" or e.key == "=" then
				step(1)
			elseif e.key == "-" or e.key == "_" then
				step(-1)
			elseif e.key == "0" then
				fit()
			else
				return nil
			end
			return true
		end,
		-- The room around the floor: a glow of its colour.
		ui.canvas {
			absolute = true,
			left = 0,
			top = 0,
			right = 0,
			bottom = 0,
			opacity = held(1),
			aria_hidden = true,
			pointer_events = "none",
			draw = function(c: any, w: number, h: number)
				Draw.draw_backdrop(c, w, h, dark())
			end,
		},
		-- The free floor: a press on it that moves carries the view along.
		ui.div {
			class = "office-ground",
			absolute = true,
			left = 0,
			top = 0,
			right = 0,
			bottom = 0,
			aria_hidden = true,
			cursor = function(): Cursor
				return if dragging:get() then "grabbing" else "grab"
			end,
			on_press = function(e: PointerEvent)
				settle()
				local v = view:peek()
				drag = { x = e.x, y = e.y, vx = v.x, vy = v.y }
			end,
			on_pointer_move = function(e: PointerEvent)
				local d = drag
				if not d then
					return
				end
				if not dragging:peek() then
					if math.abs(e.x - d.x) + math.abs(e.y - d.y) < 3 then
						return
					end
					dragging:set(true)
				end
				local b, w, h = room()
				local v = view:peek()
				go(Plan.clamp({ x = d.vx + e.x - d.x, y = d.vy + e.y - d.y, scale = v.scale, fitted = false }, b, w, h))
			end,
			on_release = function()
				drag = nil
				dragging:set(false)
			end,
		},
		ui.div {
			class = "office-world",
			absolute = true,
			left = 0,
			top = 0,
			w = world_w,
			h = world_h,
			origin = { 0, 0 },
			x = function(): number
				local v = seen()
				return v.x + v.scale * bounds().x
			end,
			y = function(): number
				local v = seen()
				return v.y + v.scale * bounds().y
			end,
			scale = function(): number
				return seen().scale
			end,
			hidden = empty,
			pointer_events = "none",
			-- The floor, drawn at its own size and shown at the plan's scale of it, where the plan puts it among the cards.
			ui.div {
				class = "office-floor-box",
				absolute = true,
				left = function(): number
					local p = plan:get()
					return p.floor.x - p.bounds.x
				end,
				top = function(): number
					local p = plan:get()
					return p.floor.y - p.bounds.y
				end,
				w = ground_w,
				h = ground_h,
				origin = { 0, 0 },
				scale = function(): number
					return plan:get().scale
				end,
				pointer_events = "none",
				ui.canvas {
					class = "office-floor",
					absolute = true,
					left = 0,
					top = 0,
					w = ground_w,
					h = ground_h,
					opacity = held(1),
					aria_hidden = true,
					pointer_events = "none",
					draw = function(c: any)
						Draw.draw(c, scene:get(), dark())
					end,
				},
				ui.canvas {
					class = "office-screens",
					absolute = true,
					left = 0,
					top = 0,
					w = ground_w,
					h = ground_h,
					opacity = held(1),
					aria_hidden = true,
					pointer_events = "none",
					draw = function(c: any)
						Draw.draw_screens(c, lit:get(), plan:get().ground, dark())
					end,
				},
			},
			ui.canvas {
				class = "office-light",
				absolute = true,
				left = 0,
				top = 0,
				w = world_w,
				h = world_h,
				opacity = held(1),
				aria_hidden = true,
				pointer_events = "none",
				draw = function(c: any)
					Draw.draw_halos(c, halos:get(), dark())
				end,
			},
			ui.each(labels :: any, label, {
				key = function(l: Label): string
					return l.key
				end,
			}),
			ui.each(seats :: any, seat, {
				key = function(p: Placed): string
					return p.id
				end,
			}),
			ui.each(flying :: any, mark, {
				key = function(f: Fly): number
					return f.n
				end,
			}),
		},
		ui.show(empty, function(): Node
			local words = props.empty
			return EmptyState {
				icon = "users-group-rounded",
				title = if words then words.title else locale.t("ds.office.empty.title"),
				body = if words then words.body else locale.t("ds.office.empty.body"),
				size = "sm",
				fill = true,
			}
		end),
		-- Along the floor's foot: what the page puts there, and the camera's controls.
		ui.row {
			class = "office-foot",
			absolute = true,
			left = 0,
			right = 0,
			bottom = 0,
			p = "$space.3",
			gap = "$space.3",
			items = "end",
			pointer_events = "none",
			hidden = empty,
			ui.row { grow = 1, min_w = 0, pointer_events = "none", props.bar },
			controls,
		},
	}
end)

return M
