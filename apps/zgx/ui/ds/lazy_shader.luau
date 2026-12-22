-- Creating a shader validates it and asks the GPU to warm it up. Keep
-- that work with the first view that actually uses it, once per VM.
return function<T>(create: () -> T): () -> T
	local cached: T? = nil
	return function(): T
		if cached ~= nil then
			return cached
		end
		local value = create()
		cached = value
		return value
	end
end
