--!strict

local Gh = require("./gh")

local DETAIL = [[
query($owner: String!, $name: String!, $number: Int!) {
  viewer { login }
  repository(owner: $owner, name: $name) {
    mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed deleteBranchOnMerge viewerPermission autoMergeAllowed
    pullRequest(number: $number) {
      id number title body url state isDraft createdAt reviewDecision additions deletions
      mergeable mergeStateStatus merged mergedAt mergedBy { login } closed closedAt
      isCrossRepository viewerDidAuthor allCommits: commits { totalCount }
      viewerCanUpdateBranch viewerCanEnableAutoMerge viewerCanDisableAutoMerge viewerCanMergeAsAdmin
      autoMergeRequest { mergeMethod enabledBy { login } }
      author { login avatarUrl(size: 96) } baseRefName headRefName headRefOid baseRefOid
      files(first: 100) { nodes { path additions deletions changeType viewerViewedState } }
      comments(first: 100) { nodes { id author { login avatarUrl(size: 96) } body createdAt url viewerDidAuthor } }
      reviews(first: 100) { nodes { author { login avatarUrl(size: 96) } body state submittedAt } }
      reviewThreads(first: 100) {
        nodes {
          id path line originalLine diffSide isResolved isOutdated
          comments(first: 100) { nodes { id author { login avatarUrl(size: 96) } body createdAt url replyTo { id } viewerDidAuthor } }
        }
      }
      commitList: commits(first: 100) {
        nodes { commit { oid abbreviatedOid messageHeadline committedDate additions deletions author { name user { login } } } }
      }
      commits(last: 1) {
        nodes { commit { statusCheckRollup { state contexts(first: 100) { nodes {
          __typename
          ... on CheckRun { name status conclusion detailsUrl databaseId checkSuite { workflowRun { databaseId } } }
          ... on StatusContext { context state targetUrl }
        } } } } }
      }
    }
  }
}]]

local LIST = [[
query($q: String!, $after: String) {
  search(query: $q, type: ISSUE, first: 30, after: $after) {
    issueCount
    pageInfo { hasNextPage endCursor }
    nodes { ... on PullRequest {
      number title url state isDraft reviewDecision mergeable additions deletions headRefName baseRefName
      repository { nameWithOwner } author { login avatarUrl(size: 96) }
      commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
    } }
  }
}]]

local FILE_STATUS: { [string]: string } = { ADDED = "added", DELETED = "deleted", RENAMED = "renamed", COPIED = "added" }

local function ci_of(state: string?): string?
	local s = string.upper(state or "")
	if s == "SUCCESS" then
		return "passed"
	elseif s == "FAILURE" or s == "ERROR" then
		return "failed"
	elseif s == "PENDING" or s == "EXPECTED" then
		return "pending"
	end
	return nil
end

local function nodes(of: any): { any }
	return if type(of) == "table" and type(of.nodes) == "table" then of.nodes else {}
end

local function parse(url: string): (string?, string?, number?)
	local owner, name, number = string.match(url or "", "^https://github%.com/([%w%-%._]+)/([%w%-%._]+)/pull/(%d+)")
	return owner, name, tonumber(number)
end

local function shape(pr: any, viewer: string?, repository: any?): any
	local r = repository or {}
	local repo = {
		squash = r.squashMergeAllowed ~= false,
		merge = r.mergeCommitAllowed ~= false,
		rebase = r.rebaseMergeAllowed ~= false,
		deleteOnMerge = r.deleteBranchOnMerge == true,
		permission = r.viewerPermission,
		autoMerge = r.autoMergeAllowed == true,
	}
	local rollup = nil
	for _, n in nodes(pr.commits) do
		rollup = n.commit and n.commit.statusCheckRollup
	end
	local checks: { any } = {}
	for _, c in nodes(rollup and rollup.contexts) do
		if c.__typename == "StatusContext" then
			table.insert(checks, { name = c.context, context = c.context, state = c.state, targetUrl = c.targetUrl })
		else
			local run = c.checkSuite and c.checkSuite.workflowRun
			table.insert(checks, { name = c.name, status = c.status, conclusion = c.conclusion, detailsUrl = c.detailsUrl, job = c.databaseId, run = run and run.databaseId })
		end
	end
	local files: { any } = {}
	for _, f in nodes(pr.files) do
		table.insert(files, { path = f.path, additions = f.additions, deletions = f.deletions, status = FILE_STATUS[f.changeType or ""] or "modified", viewed = f.viewerViewedState == "VIEWED" })
	end
	local threads: { any } = {}
	for _, t in nodes(pr.reviewThreads) do
		table.insert(threads, {
			id = t.id,
			path = t.path,
			line = t.line,
			originalLine = t.originalLine,
			diffSide = t.diffSide,
			isResolved = t.isResolved,
			isOutdated = t.isOutdated,
			comments = nodes(t.comments),
		})
	end
	local ci = ci_of(rollup and rollup.state)
	return {
		id = pr.id,
		title = pr.title or "",
		body = pr.body or "",
		url = pr.url,
		number = pr.number,
		author = pr.author,
		baseRefName = pr.baseRefName,
		headRefName = pr.headRefName,
		state = pr.state,
		isDraft = pr.isDraft,
		createdAt = pr.createdAt,
		reviewDecision = pr.reviewDecision,
		additions = pr.additions,
		deletions = pr.deletions,
		headRefOid = pr.headRefOid,
		baseRefOid = pr.baseRefOid,
		ci = { state = if #checks == 0 and rollup == nil then "noChecks" else ci, totalCount = #checks },
		statusCheckRollup = checks,
		files = files,
		comments = nodes(pr.comments),
		reviews = nodes(pr.reviews),
		reviewThreads = threads,
		viewerLogin = viewer,
		mergeable = pr.mergeable,
		mergeStateStatus = pr.mergeStateStatus,
		merged = pr.merged,
		mergedAt = pr.mergedAt,
		mergedBy = pr.mergedBy,
		closedAt = pr.closedAt,
		isCrossRepository = pr.isCrossRepository,
		viewerDidAuthor = pr.viewerDidAuthor,
		commitCount = pr.allCommits and pr.allCommits.totalCount,
		commits = (function(): { any }
			local out: { any } = {}
			for _, n in nodes(pr.commitList) do
				local c = n.commit or {}
				table.insert(out, {
					oid = c.oid,
					short = c.abbreviatedOid,
					headline = c.messageHeadline or "",
					at = c.committedDate,
					additions = c.additions,
					deletions = c.deletions,
					author = (c.author and c.author.user and c.author.user.login) or (c.author and c.author.name),
				})
			end
			return out
		end)(),
		canUpdate = pr.viewerCanUpdateBranch == true,
		canAutoMerge = pr.viewerCanEnableAutoMerge == true or pr.viewerCanDisableAutoMerge == true,
		canBypass = pr.viewerCanMergeAsAdmin == true,
		autoMerge = if type(pr.autoMergeRequest) == "table" then { method = pr.autoMergeRequest.mergeMethod, by = pr.autoMergeRequest.enabledBy and pr.autoMergeRequest.enabledBy.login } else nil,
		repo = repo,
	}
end

local function item(pr: any): any
	local state = nil
	for _, n in nodes(pr.commits) do
		state = n.commit and n.commit.statusCheckRollup and n.commit.statusCheckRollup.state
	end
	local review = string.upper(pr.reviewDecision or "")
	return {
		number = pr.number,
		title = pr.title,
		url = pr.url,
		state = string.lower(pr.state or "open"),
		head = pr.headRefName,
		base = pr.baseRefName,
		repository = pr.repository and pr.repository.nameWithOwner,
		author = pr.author,
		isDraft = pr.isDraft,
		reviewDecision = if review == "APPROVED" then "approved" elseif review == "CHANGES_REQUESTED" then "changesRequested" else "unknown",
		mergeability = if pr.mergeable == "CONFLICTING" then "conflicting" else "mergeable",
		ci = { state = ci_of(state) },
		additions = pr.additions,
		deletions = pr.deletions,
	}
end

local function encoded(path: string): string
	return (string.gsub(path, "[^%w%-%._~/]", function(c: string): string
		return string.format("%%%02X", string.byte(c))
	end))
end

local function github_remote(url: string?): string?
	if type(url) ~= "string" then
		return nil
	end
	local owner, name = string.match(`/{url}`, "[/@]github%.com[:/]+([%w%-_%.]+)/([%w%-_%.]+)/?$")
	if not owner then
		return nil
	end
	name = string.gsub(name :: string, "%.git$", "")
	if name == "" or owner == "." or owner == ".." or name == "." or name == ".." then
		return nil
	end
	return `{owner}/{name}`
end

local function remote_repository(listing: string?): string?
	local by_remote: { [string]: string } = {}
	local distinct: { [string]: boolean } = {}
	local count = 0
	for line in string.gmatch(listing or "", "[^\n]+") do
		local remote, url = string.match(line, "^(%S+)%s+(%S+)")
		local repo = github_remote(url)
		if remote and repo then
			by_remote[remote] = by_remote[remote] or repo
			if not distinct[repo] then
				distinct[repo] = true
				count += 1
			end
		end
	end
	for _, remote in { "upstream", "github", "origin" } do
		if by_remote[remote] then
			return by_remote[remote]
		end
	end
	if count == 1 then
		local only = next(distinct)
		return only
	end
	return nil
end

return function(wavex: any)
	local gh = Gh(wavex)
	local M = {}
	M.task = gh.task
	M.parse = parse
	M.github_remote = github_remote
	M.remote_repository = remote_repository

	local function failed(why: string): Gh.Task
		return gh.task(function(_resolve, reject)
			reject(why)
		end)
	end

	local FRESH_SECONDS = 5 * 60

	function M.pr(url: string, refresh: boolean?, kept: ((d: any) -> ())?): Gh.Task
		local owner, name, number = parse(url)
		if not owner then
			return failed(wavex.s("pulls.not_pr"))
		end
		local key = `pr:{owner}/{name}#{number}`
		return gh.task(function(resolve, reject)
			local function ask()
				gh.graphql(DETAIL, { owner = owner, name = name, number = number }):after(function(data: any)
					local pr = data.repository and data.repository.pullRequest
					if not pr then
						reject(wavex.s("pulls.not_found"))
						return
					end
					local d = shape(pr, data.viewer and data.viewer.login, data.repository)
					gh.keep(key, d)
					resolve(d)
				end, reject)
			end
			if refresh or not kept then
				ask()
				return
			end
			gh.cached(key, function(value: any?, at: number?)
				if value then
					(kept :: (d: any) -> ())(value)
					if at and os.time() - at < FRESH_SECONDS then
						resolve(value)
						return
					end
				end
				ask()
			end)
		end)
	end

	function M.diff(url: string, at: { head: string?, base: string? }): Gh.Task
		local owner, name, number = parse(url)
		if not owner then
			return failed(wavex.s("pulls.not_pr"))
		end
		local key = `diff:{owner}/{name}#{number}:{at.head or ""}:{at.base or ""}`
		return gh.task(function(resolve, reject)
			local function ask()
				gh.text(`repos/{owner}/{name}/pulls/{number}`, "application/vnd.github.v3.diff"):after(function(text: string)
					if at.head and at.base then
						gh.keep(key, text)
					end
					resolve(text)
				end, reject)
			end
			if at.head and at.base then
				gh.cached(key, function(value: any?)
					if type(value) == "string" then
						resolve(value)
					else
						ask()
					end
				end)
			else
				ask()
			end
		end)
	end

	function M.comment(url: string, body: string): Gh.Task
		local owner, name, number = parse(url)
		return if owner then gh.rest("POST", `repos/{owner}/{name}/issues/{number}/comments`, { body = body }) else failed(wavex.s("pulls.not_pr"))
	end

	function M.line_comment(url: string, at: { path: string, line: number, side: string, commit: string }, body: string): Gh.Task
		local owner, name, number = parse(url)
		if not owner then
			return failed(wavex.s("pulls.not_pr"))
		end
		return gh.rest("POST", `repos/{owner}/{name}/pulls/{number}/comments`, {
			body = body,
			commit_id = at.commit,
			path = at.path,
			line = at.line,
			side = at.side,
		})
	end

	function M.reply(_url: string, thread: string, body: string): Gh.Task
		return gh.task(function(resolve, reject)
			gh.graphql(
				"mutation($id: ID!, $body: String!) { addPullRequestReviewThreadReply(input: { pullRequestReviewThreadId: $id, body: $body }) { comment { id author { login avatarUrl(size: 96) } } } }",
				{ id = thread, body = body }
			):after(function(data: any)
				local reply = data.addPullRequestReviewThreadReply
				resolve(reply and reply.comment or {})
			end, reject)
		end)
	end

	function M.resolve(_url: string, thread: string, resolved: boolean): Gh.Task
		local verb = if resolved then "resolveReviewThread" else "unresolveReviewThread"
		return gh.graphql(`mutation($id: ID!) \{ {verb}(input: \{ threadId: $id \}) \{ thread \{ id isResolved \} \} \}`, { id = thread })
	end

	function M.edit(id: string, body: string, review: boolean): Gh.Task
		if review then
			return gh.graphql("mutation($id: ID!, $body: String!) { updatePullRequestReviewComment(input: { pullRequestReviewCommentId: $id, body: $body }) { pullRequestReviewComment { id } } }", { id = id, body = body })
		end
		return gh.graphql("mutation($id: ID!, $body: String!) { updateIssueComment(input: { id: $id, body: $body }) { issueComment { id } } }", { id = id, body = body })
	end

	function M.delete(id: string, review: boolean): Gh.Task
		if review then
			return gh.graphql("mutation($id: ID!) { deletePullRequestReviewComment(input: { id: $id }) { clientMutationId } }", { id = id })
		end
		return gh.graphql("mutation($id: ID!) { deleteIssueComment(input: { id: $id }) { clientMutationId } }", { id = id })
	end

	function M.merge(url: string, d: any, method: string, delete_branch: boolean): Gh.Task
		local owner, name = parse(url)
		if not owner or type(d.id) ~= "string" then
			return failed(wavex.s("pulls.not_pr"))
		end
		local how = if method == "rebase" then "REBASE" elseif method == "merge" then "MERGE" else "SQUASH"
		return gh.task(function(resolve, reject)
			gh.graphql(
				"mutation($id: ID!, $how: PullRequestMergeMethod!, $head: GitObjectID) { mergePullRequest(input: { pullRequestId: $id, mergeMethod: $how, expectedHeadOid: $head }) { pullRequest { merged } } }",
				{ id = d.id, how = how, head = d.headRefOid }
			):after(function(data: any)
				local merged = data.mergePullRequest and data.mergePullRequest.pullRequest and data.mergePullRequest.pullRequest.merged
				if not merged then
					reject(wavex.s("pulls.not_merged"))
					return
				end
				if delete_branch and not d.isCrossRepository and type(d.headRefName) == "string" and d.headRefName ~= "" then
					gh.rest("DELETE", `repos/{owner}/{name}/git/refs/heads/{encoded(d.headRefName)}`):after(function()
						resolve({ merged = true, deleted = true })
					end, function(why: string)
						resolve({ merged = true, deleted = false, why = why })
					end)
				else
					resolve({ merged = true })
				end
			end, reject)
		end)
	end

	function M.auto_merge(id: string, enable: boolean, method: string?): Gh.Task
		if not enable then
			return gh.graphql("mutation($id: ID!) { disablePullRequestAutoMerge(input: { pullRequestId: $id }) { pullRequest { id } } }", { id = id })
		end
		local how = if method == "rebase" then "REBASE" elseif method == "merge" then "MERGE" else "SQUASH"
		return gh.graphql("mutation($id: ID!, $how: PullRequestMergeMethod!) { enablePullRequestAutoMerge(input: { pullRequestId: $id, mergeMethod: $how }) { pullRequest { id } } }", { id = id, how = how })
	end

	-- GitHub's "viewed" mark on a file, for this person.
	function M.viewed(id: string, path: string, on: boolean): Gh.Task
		local verb = if on then "markFileAsViewed" else "unmarkFileAsViewed"
		return gh.graphql("mutation($id: ID!, $path: String!) { " .. verb .. "(input: { pullRequestId: $id, path: $path }) { pullRequest { id } } }", { id = id, path = path })
	end

	-- A whole review at once: its line comments, summary and verdict.
	function M.submit_review(id: string, event: string, body: string?, threads: { { path: string, line: number, side: string, body: string } }): Gh.Task
		local vars: { [string]: any } = { id = id, event = event, threads = threads }
		if body and string.match(body, "%S") then
			vars.body = body
		end
		return gh.graphql(
			"mutation($id: ID!, $event: PullRequestReviewEvent!, $body: String, $threads: [DraftPullRequestReviewThread]) { addPullRequestReview(input: { pullRequestId: $id, event: $event, body: $body, threads: $threads }) { pullRequestReview { id state } } }",
			vars
		)
	end

	-- The changes between two commits, as a diff.
	function M.compare(url: string, from: string, to: string): Gh.Task
		local owner, name = parse(url)
		if not owner then
			return failed(wavex.s("pulls.not_pr"))
		end
		local key = `cmp:{owner}/{name}:{from}...{to}`
		return gh.task(function(resolve, reject)
			gh.cached(key, function(value: any?)
				if type(value) == "string" then
					resolve(value)
					return
				end
				gh.text(`repos/{owner}/{name}/compare/{from}...{to}`, "application/vnd.github.v3.diff"):after(function(text: string)
					gh.keep(key, text)
					resolve(text)
				end, reject)
			end)
		end)
	end

	local logs: { [string]: string } = {}
	-- A check run's log, kept once the job has finished.
	function M.job_log(url: string, job: number, finished: boolean): Gh.Task
		local owner, name = parse(url)
		if not owner then
			return failed(wavex.s("pulls.not_pr"))
		end
		local key = `{owner}/{name}:{job}`
		return gh.task(function(resolve, reject)
			if logs[key] then
				resolve(logs[key])
				return
			end
			gh.raw(`repos/{owner}/{name}/actions/jobs/{job}/logs`):after(function(text: string)
				if finished then
					logs[key] = text
				end
				resolve(text)
			end, reject)
		end)
	end

	function M.rerun_failed(url: string, run: number): Gh.Task
		local owner, name = parse(url)
		if not owner then
			return failed(wavex.s("pulls.not_pr"))
		end
		return gh.rest("POST", `repos/{owner}/{name}/actions/runs/{run}/rerun-failed-jobs`)
	end

	function M.close(id: string): Gh.Task
		return gh.graphql("mutation($id: ID!) { closePullRequest(input: { pullRequestId: $id }) { pullRequest { state } } }", { id = id })
	end

	function M.reopen(id: string): Gh.Task
		return gh.graphql("mutation($id: ID!) { reopenPullRequest(input: { pullRequestId: $id }) { pullRequest { state } } }", { id = id })
	end

	function M.ready(id: string, ready: boolean): Gh.Task
		if ready then
			return gh.graphql("mutation($id: ID!) { markPullRequestReadyForReview(input: { pullRequestId: $id }) { pullRequest { isDraft } } }", { id = id })
		end
		return gh.graphql("mutation($id: ID!) { convertPullRequestToDraft(input: { pullRequestId: $id }) { pullRequest { isDraft } } }", { id = id })
	end

	function M.update_branch(id: string): Gh.Task
		return gh.graphql("mutation($id: ID!) { updatePullRequestBranch(input: { pullRequestId: $id }) { pullRequest { id } } }", { id = id })
	end

	function M.review(id: string, event: string, body: string?): Gh.Task
		local vars: { [string]: any } = { id = id, event = event }
		if body and string.match(body, "%S") then
			vars.body = body
		end
		return gh.graphql(
			"mutation($id: ID!, $event: PullRequestReviewEvent!, $body: String) { addPullRequestReview(input: { pullRequestId: $id, event: $event, body: $body }) { pullRequestReview { id state } } }",
			vars
		)
	end

	function M.file_url(url: string, path: string, commit: string?): string?
		local owner, name = parse(url)
		if not owner or not commit or commit == "" then
			return nil
		end
		return `https://github.com/{owner}/{name}/blob/{commit}/{encoded(path)}`
	end

	-- GitHub's search words for the board's narrower filters.
	local STATE_Q: { [string]: string } = { open = " is:open", merged = " is:merged", closed = " is:closed is:unmerged", all = "" }
	local CHECKS_Q: { [string]: string } = { failing = " status:failure", running = " status:pending", passing = " status:success" }
	local REVIEW_Q: { [string]: string } = { approved = " review:approved", changes = " review:changes_requested", required = " review:required" }
	function M.list(repository: string, opts: { filter: string?, state: string?, checks: string?, review: string?, after: string?, refresh: boolean?, cached: boolean? }?): Gh.Task
		local o = opts or {}
		local filter = o.filter or "authored"
		local state = if o.state and STATE_Q[o.state] then o.state else "open"
		local q = `repo:{repository} is:pr{STATE_Q[state]} sort:updated-desc`
		if filter == "authored" then
			q ..= " author:@me"
		elseif filter == "reviewing" then
			q ..= " review-requested:@me"
		end
		q ..= (CHECKS_Q[o.checks or ""] or "") .. (REVIEW_Q[o.review or ""] or "")
		local key = if state == "open" and not CHECKS_Q[o.checks or ""] and not REVIEW_Q[o.review or ""]
			then `list:{repository}:{filter}`
			else `list:{repository}:{filter}:{state}:{o.checks or ""}:{o.review or ""}`
		return gh.task(function(resolve, reject)
			local function ask()
				gh.graphql(LIST, { q = q, after = o.after }):after(function(data: any)
					local search = data.search or {}
					local items: { any } = {}
					for _, pr in nodes(search) do
						if pr.number then
							table.insert(items, item(pr))
						end
					end
					local info = search.pageInfo or {}
					local page = {
						items = items,
						nextCursor = if info.hasNextPage then info.endCursor else nil,
						totalCount = search.issueCount,
						fetchedAt = os.date("!%Y-%m-%dT%H:%M:%SZ"),
					}
					if not o.after then
						gh.keep(key, page)
					end
					resolve(page)
				end, reject)
			end
			if o.cached and not o.after and not o.refresh then
				gh.cached(key, function(value: any?)
					if type(value) == "table" then
						resolve(value)
					else
						ask()
					end
				end)
			elseif o.refresh and not o.after then
				gh.cached(key, function(value: any?, at: number?)
					if type(value) == "table" and at and os.time() - at < 15 then
						resolve(value)
					else
						ask()
					end
				end)
			else
				ask()
			end
		end)
	end

	function M.repository(path: string?): Gh.Task
		if type(path) ~= "string" or path == "" then
			return failed(wavex.s("pulls.no_folder"))
		end
		local key = `repo:{path}`
		return gh.task(function(resolve, reject)
			gh.cached(key, function(value: any?)
				if type(value) == "string" and value ~= "" then
					resolve(value)
					return
				end
				local function found(name: string)
					gh.keep(key, name)
					resolve(name)
				end
				local function from_remotes()
					wavex.run("git", { "remote", "-v" }, { cwd = path, timeout = 30 }):after(function(r: any)
						local name = if type(r) == "table" and r.status == 0 then remote_repository(r.stdout) else nil
						if name then
							found(name)
						else
							reject(wavex.s("pulls.no_repo"))
						end
					end, function(err: any)
						reject(tostring(if type(err) == "table" and err.message then err.message else err))
					end)
				end
				wavex.run("gh", { "repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner" }, { cwd = path, timeout = 30 }):after(function(r: any)
					local name = if type(r) == "table" and r.status == 0 then string.match(r.stdout or "", "^%s*(%S+)") else nil
					if name and string.match(name, "^[^/]+/[^/]+$") then
						found(name)
					else
						from_remotes()
					end
				end, function()
					from_remotes()
				end)
			end)
		end)
	end

	-- What a new pull request needs to know: the default branch, the branches it can go into, the template.
	local NEW_PR = [[query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    defaultBranchRef { name }
    refs(refPrefix: "refs/heads/", first: 100, orderBy: { field: TAG_COMMIT_DATE, direction: DESC }) { nodes { name } }
    pullRequestTemplates { filename body }
  }
}]]
	function M.new_pr_info(repo: string): Gh.Task
		local owner, name = string.match(repo, "^([^/]+)/([^/]+)$")
		if not owner then
			return failed(wavex.s("pulls.no_repo"))
		end
		return gh.task(function(resolve, reject)
			gh.graphql(NEW_PR, { owner = owner, name = name }):after(function(data: any)
				local r = type(data) == "table" and data.repository or nil
				if type(r) ~= "table" then
					reject(wavex.s("pulls.no_repo"))
					return
				end
				local default = r.defaultBranchRef and r.defaultBranchRef.name or nil
				local branches: { string } = {}
				if default then
					table.insert(branches, default)
				end
				for _, n in nodes(r.refs) do
					if type(n.name) == "string" and n.name ~= default then
						table.insert(branches, n.name)
					end
				end
				local template: string? = nil
				for _, t in (if type(r.pullRequestTemplates) == "table" then r.pullRequestTemplates else {}) do
					if type(t.body) == "string" and string.match(t.body, "%S") then
						template = t.body
						break
					end
				end
				resolve({ default = default, branches = branches, template = template })
			end, reject)
		end)
	end

	-- The headlines of the commits a branch adds to its base, oldest first, once GitHub has both.
	function M.branch_commits(repo: string, base: string, head: string): Gh.Task
		return gh.task(function(resolve, reject)
			gh.rest("GET", `repos/{repo}/compare/{base}...{head}`):after(function(out: any)
				local list = {}
				for _, c in (type(out) == "table" and type(out.commits) == "table" and out.commits or {}) do
					local message = c.commit and c.commit.message or ""
					table.insert(list, { headline = string.match(message, "^[^\n]*") or "" })
				end
				resolve(list)
			end, reject)
		end)
	end

	function M.create_pr(repo: string, pr: { title: string, body: string, head: string, base: string, draft: boolean }): Gh.Task
		return gh.rest("POST", `repos/{repo}/pulls`, { title = pr.title, body = pr.body, head = pr.head, base = pr.base, draft = pr.draft })
	end

	M.graphql = gh.graphql
	M.cached = gh.cached
	M.keep = gh.keep
	M.ci_of = ci_of
	M.nodes = nodes
	return M
end
