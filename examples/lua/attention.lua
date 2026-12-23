-- Only the host can grant a specific pending approval.
if item.kind == "approval" then
    return { urgency = 250, approve = may_approve }
end
return { hide = item.state == "resolved" }
