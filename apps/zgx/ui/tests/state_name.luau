--!strict
-- A module's state by its full name ("ds/lightbox.luau::open"), for a name more than one module has.
-- zgx spells the module's part with the system's path separator (`ds\lightbox.luau::open` on Windows): this finds it either way.
-- A name only one module has needs none of this: tests give it bare ("shell_sidebar_folded"), and zgx finds it.
return function(app: any, name: string): string
	local back = (string.gsub(name, "/", "\\"))
	for _, n in app:states() do
		if n == name or n == back then
			return n
		end
	end
	return name
end
