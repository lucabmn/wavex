//! Bounded follow-up queries. Only IDs and cursors come from GitHub.
use super::*;

struct Page {
    path: String,
    id: Value,
    cursor: Value,
    query: String,
}

fn next(value: &Value, path: &str) -> Option<Page> {
    if let Some(items) = value.as_array() {
        return items.iter().enumerate().find_map(|(i,v)| next(v,&format!("{path}/{i}")));
    }
    let object = value.as_object()?;
    for (key,child) in object {
        let path = format!("{path}/{key}");
        let info = &child["pageInfo"];
        if info["hasNextPage"] != true && info["hasPreviousPage"] != true {
            if let Some(p) = next(child,&path) { return Some(p) }
            continue;
        }
        let (kind,field) = match (string(value,"__typename"),key.as_str()) {
            ("Repository","issues") => ("Repository", "issues(first:50,after:$cursor,orderBy:{field:UPDATED_AT,direction:DESC})"),
            ("Repository","pullRequests") => ("Repository","pullRequests(first:50,after:$cursor,orderBy:{field:UPDATED_AT,direction:DESC})"),
            ("Repository","releases") => ("Repository","releases(first:30,after:$cursor,orderBy:{field:CREATED_AT,direction:DESC})"),
            ("Issue","comments") => ("Issue","comments(last:50,before:$cursor)"),
            ("PullRequest","comments") => ("PullRequest","comments(last:50,before:$cursor)"),
            ("Issue","labels") => ("Issue","labels(first:100,after:$cursor)"),
            ("PullRequest","labels") => ("PullRequest","labels(first:100,after:$cursor)"),
            ("Issue","timelineItems") => ("Issue","timelineItems(last:50,before:$cursor,itemTypes:[LABELED_EVENT])"),
            ("PullRequest","timelineItems") => ("PullRequest","timelineItems(last:50,before:$cursor,itemTypes:[READY_FOR_REVIEW_EVENT,REVIEW_REQUESTED_EVENT,MERGED_EVENT])"),
            ("PullRequest","reviews") => ("PullRequest","reviews(last:50,before:$cursor)"),
            ("PullRequest","reviewThreads") => ("PullRequest","reviewThreads(last:40,before:$cursor)"),
            ("PullRequestReviewThread","comments") => ("PullRequestReviewThread","comments(last:50,before:$cursor)"),
            _ => continue,
        };
        let selection = match (kind,key.as_str()) {
            ("Repository","issues") => "id __typename title url createdAt authorAssociation author { ...actor } labels(first:50) { pageInfo { endCursor hasNextPage } nodes { name } } comments(last:20) { pageInfo { startCursor hasPreviousPage } nodes { ...comment } } timelineItems(last:20,itemTypes:[LABELED_EVENT]) { pageInfo { startCursor hasPreviousPage } nodes { ... on LabeledEvent { id createdAt actor { ...actor } label { name } } } }",
            ("Repository","pullRequests") => "id __typename title url createdAt headRefName baseRefName authorAssociation author { ...actor } labels(first:50) { pageInfo { endCursor hasNextPage } nodes { name } } comments(last:20) { pageInfo { startCursor hasPreviousPage } nodes { ...comment } } timelineItems(last:20,itemTypes:[READY_FOR_REVIEW_EVENT,REVIEW_REQUESTED_EVENT,MERGED_EVENT]) { pageInfo { startCursor hasPreviousPage } nodes { ...timeline } } commits(last:1) { nodes { commit { statusCheckRollup { contexts(first:100) { nodes { ... on CheckRun { id name status conclusion completedAt } ... on StatusContext { id context state createdAt } } } } } } }",
            (_,"releases") => "id name tagName url publishedAt author { ...actor }",
            (_,"labels") => "name",
            ("Issue","timelineItems") => "... on LabeledEvent { id createdAt actor { ...actor } label { name } }",
            (_,"timelineItems") => "...timeline",
            (_,"reviews") => "id body state submittedAt authorAssociation viewerDidAuthor author { ...actor }",
            (_,"reviewThreads") => "id __typename isResolved comments(last:5) { pageInfo { startCursor hasPreviousPage } nodes { ...inline } }",
            ("PullRequestReviewThread",_) => "...inline",
            _ => "...comment",
        };
        let selection = selection
            .replace("...timeline","__typename ... on ReadyForReviewEvent { id createdAt actor { ...actor } } ... on ReviewRequestedEvent { id createdAt actor { ...actor } } ... on MergedEvent { id createdAt actor { ...actor } }")
            .replace("...inline","id body createdAt path line authorAssociation viewerDidAuthor author { ...actor }")
            .replace("...comment","id body createdAt authorAssociation viewerDidAuthor author { ...actor }")
            .replace("...actor","... on User { id } login __typename");
        let (page,cursor) = if info["hasNextPage"] == true {
            ("endCursor hasNextPage",&info["endCursor"])
        } else { ("startCursor hasPreviousPage",&info["startCursor"]) };
        let query = format!("query($id:ID!,$cursor:String!) {{ node(id:$id) {{ ... on {kind} {{
            more:{field} {{ pageInfo {{ {page} }} nodes {{ {selection} }} }} }} }} }}");
        return Some(Page { path, id:value["id"].clone(), cursor:cursor.clone(),query });
    }
    None
}

pub(super) async fn expand(gh:&GitHubCli, root:&mut Value) -> std::result::Result<bool,ChangeRequestError> {
    for _ in 1..5 {
        let Some(p) = next(root,"") else { return Ok(false) };
        let response = gh.poll_request(&p.query,json!({"id":p.id,"cursor":p.cursor})).await?;
        let more = &response["data"]["node"]["more"];
        let Some(extra) = more["nodes"].as_array() else { return Ok(true) };
        let Some(dest) = root.pointer_mut(&p.path) else { return Ok(true) };
        let Some(items) = dest["nodes"].as_array_mut() else { return Ok(true) };
        items.extend(extra.iter().cloned());
        dest["pageInfo"] = more["pageInfo"].clone();
    }
    Ok(next(root,"").is_some())
}

#[tokio::test]
async fn follows_comment_cursor_without_interpolating_it() {
    let mut root = json!({"p0":{"id":"pr","__typename":"PullRequest","comments":{
        "nodes":[],"pageInfo":{"hasPreviousPage":true,"startCursor":"foreign"}}}});
    let page = next(&root,"").unwrap();
    assert!(!page.query.contains("foreign"));
    let gh = GitHubCli::for_test_response(json!({"data":{"node":{"more":{"nodes":[{"id":"older"}]}}}}));
    assert!(!expand(&gh,&mut root).await.unwrap());
    assert_eq!(root["p0"]["comments"]["nodes"][0]["id"],"older");
}
