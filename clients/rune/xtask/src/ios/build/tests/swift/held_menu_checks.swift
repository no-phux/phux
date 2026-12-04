
@MainActor func show(_ menu: HeldMenu, _ host: UIView, _ request: UInt64) -> UIButton {
    menu.show(["request": request, "rect": [1.0, 2.0, 44.0, 44.0],
               "items": [["id": "fold", "title": "Fold"]]], over: host)
    return host.children.first as! UIButton
}
@MainActor func end(_ button: UIButton, _ animator: Animator?) {
    button.contextMenuInteraction(button.contextMenuInteraction!,
        willEndFor: UIContextMenuConfiguration(), animator: animator)
}
// Actual callbacks must accept a selected action before, during, or after
// visual disappearance. UIKit promises no ordering between these callbacks.
for order in 0..<3 {
    let menu = HeldMenu(), host = UIView(), animator = Animator()
    var picked: [UInt64] = [], dismissed: [UInt64] = []
    menu.picked = { request, verb in
        precondition(verb == "fold")
        picked.append(request)
    }
    menu.dismissed = { dismissed.append($0) }
    let button = show(menu, host, 41), action = button.menu!.children[0]
    if order == 0 { action.invoke() }
    end(button, animator)
    if order == 1 { action.invoke() }
    animator.finish()
    if order == 2 { action.invoke() }
    action.invoke()
    animator.finish()
    precondition(picked == [41], "one action, its original request")
    precondition(dismissed == (order == 2 ? [41] : []))
    precondition(host.children.isEmpty, "only the ended anchor is removed")
}
// A delayed end/action from A cannot clear B or borrow its identity.
let menu = HeldMenu(), host = UIView(), animator = Animator()
var picked: [UInt64] = [], dismissed: [UInt64] = []
menu.picked = { request, _ in picked.append(request) }
menu.dismissed = { dismissed.append($0) }
let old = show(menu, host, 51), oldAction = old.menu!.children[0]
end(old, animator)
let new = show(menu, host, 52), newAction = new.menu!.children[0]
animator.finish()
oldAction.invoke()
precondition(picked.isEmpty && dismissed.isEmpty)
precondition(host.children.count == 1 && host.children[0] === new)
newAction.invoke()
precondition(picked == [52])
// Invalidation precedes synchronous reentry during programmatic dismissal.
let revoked = show(menu, host, 53), revokedAction = revoked.menu!.children[0]
revoked.contextMenuInteraction!.onDismiss = { revokedAction.invoke() }
menu.reconcile(nil)
precondition(picked == [52])
precondition(host.children.isEmpty)
// Nil animator and repeated callbacks still report visual dismissal only once.
let last = show(menu, host, 54), lastAction = last.menu!.children[0]
end(last, nil)
end(last, nil)
precondition(dismissed == [54])
lastAction.invoke()
precondition(picked == [52, 54], "visual dismissal alone is not cancellation")
