---@meta _
-- Printed by phux lua types.

--- Context for actions, key functions, event handlers, and timers.
---@class Rex.Context
---@field session_id? string
---@field block_id? string
---@field client_id? string
---@field origin string
---@field server? string

---@class Rex.KeyEvent
---@field keybinding string
---@field prefix? string[]

---@alias Rex.Args table<string, any>
---@alias Rex.KeyHandler fun(ctx: Rex.Context, event: Rex.KeyEvent): boolean?
---@alias Rex.KeyTarget string|Rex.KeyHandler
---@alias Rex.EventHandler fun(ctx: Rex.Context, event: Rex.Args)
---@alias Rex.WaitFilter Rex.Args|fun(event: Rex.Args, ctx: Rex.Context): boolean

---@class Rex.Action
---@field name string
---@field title string
---@field run fun(ctx: Rex.Context, args: Rex.Args): any
---@field description? string
---@field category? string
---@field keywords? string
---@field args? Rex.Args
---@field repeats? boolean

---@class Rex.BindingFilter
---@field key? string Chords only, e.g. "ctrl+h". Filter the mode separately.
---@field mode? string
---@field action? string

---@class Rex.Binding: Rex.BindingFilter
---@field key string
---@field fn? Rex.KeyHandler
---@field args? any
---@field source? string

---@class Rex.Mode
---@field name string
---@field exclusive boolean
---@field source? string

---@class Rex.HostSpec
---@field label string
---@field endpoint? string
---@field endpoints? string[]

---@class Rex.Matcher
---@field matcher string
---@field prefix? string
---@field dir? string
---@overload fun(options: Rex.Args): Rex.Matcher

---@class Rex.Matchers
---@field uuid Rex.Matcher
---@field id Rex.Matcher
---@field name Rex.Matcher
---@field any Rex.Matcher
---@field under fun(dir: string): Rex.Matcher

---@class Rex.Json
---@field encode fun(value: any, options?: { indent?: boolean }): string?, string?
---@field decode fun(text: string): any, string?

---@class Rex.Client
---@field queue fun(action: string, args?: Rex.Args)

---@class Rex.LayoutNode
---@field block? Rex.Args
---@field split? Rex.LayoutSplit

---@class Rex.LayoutSplit
---@field direction "horizontal"|"vertical"
---@field ratio number
---@field before Rex.LayoutNode
---@field after Rex.LayoutNode

---@class Rex.Layout
---@field block fun(spec: Rex.Args): Rex.LayoutNode
---@field horizontal fun(ratio: number, before: Rex.LayoutNode, after: Rex.LayoutNode): Rex.LayoutNode
---@field vertical fun(ratio: number, before: Rex.LayoutNode, after: Rex.LayoutNode): Rex.LayoutNode

---@class Rex.Prompt
---@field title string
---@field placeholder? string Hint shown while the field is empty.
---@field value? string Initial input text or picker filter.
---@field confirm? string Submit label.
---@field timeout? number Seconds, greater than 0 and at most 3600. Default: 300.

---@class Rex.PickItem
---@field id string
---@field title? string
---@field subtitle? string
---@field icon? string
---@field detail? string
---@field selected? boolean Initially checked in a multiple-choice picker.

---@class Rex.Pick: Rex.Prompt
---@field items (string|Rex.PickItem)[] Up to 2000 distinct IDs. Index from 1 without gaps.
---@field multiple? boolean Tab toggles items. Returns IDs in list order.
---@field allow_other? boolean Accept unmatched text as { text = ... }. Incompatible with multiple.

---@class Rex.Ui
---@field input fun(spec: Rex.Prompt): string?, string?, string?
---@field pick fun(spec: Rex.Pick): string|string[]|{ text: string }|nil, string?, string?

---@class Rex.ExecOptions
---@field cwd? string
---@field env? table<string, string|number|false>
---@field clear_env? boolean
---@field stdin? string
---@field timeout? number
---@field stdout? boolean
---@field stderr? boolean
---@field text? boolean

---@class Rex.ExecStartOptions: Rex.ExecOptions
---@field stdin? string|true
---@field stdout? boolean|fun(chunk: string)
---@field stderr? boolean|fun(chunk: string)
---@field detach? boolean

---@class Rex.ExecResult
---@field code integer
---@field signal? string
---@field stdout string
---@field stderr string
---@field timed_out? boolean
---@field ok boolean

---@class Rex.Process
---@field pid integer
---@field wait fun(self: Rex.Process, seconds?: number): Rex.ExecResult?, string?
---@field write fun(self: Rex.Process, data: string): boolean?, string?
---@field close_stdin fun(self: Rex.Process)
---@field kill fun(self: Rex.Process, signal?: string|integer): boolean
---@field running fun(self: Rex.Process): boolean

---@class Rex.Exec
---@overload fun(argv: (string|number)[], options?: Rex.ExecOptions): Rex.ExecResult?, string?
---@field start fun(argv: (string|number)[], options?: Rex.ExecStartOptions): Rex.Process?, string?

---@class Rex.Timer
---@field cancel fun(self: Rex.Timer)
---@field active fun(self: Rex.Timer): boolean

---@class Rex.Block
---@field call fun(creator: string, method: string, args?: Rex.Args): any, string?

--- Host-specific Rex calls. A failed call returns nil and an error message.
---@class Rex.Remote
---@field call fun(method: string, args?: Rex.Args): any, string?
---@field session table<string, fun(args?: Rex.Args): any, string?>
---@field block Rex.Block

--- Global available in phux Lua configuration and scripts.
---@class Rex: Rex.Remote
---@field action fun(spec: Rex.Action)
---@field invoke fun(action: string, args?: Rex.Args): any, string?
---@field bind fun(key: string, target: Rex.KeyTarget, args?: any)
---@field unbind fun(key: string|Rex.Binding|{ mode: string }, target?: Rex.KeyTarget): integer
---@field bindings fun(filter?: Rex.BindingFilter): Rex.Binding[]
---@field mode fun(name: string, options?: { exclusive?: boolean })
---@field modes fun(): Rex.Mode[]
---@field client Rex.Client
---@field layout Rex.Layout
---@field servers fun(): string[]
---@field server fun(label: string): Rex.Remote
---@field set fun(key: string, value: any)
---@field host fun(spec: Rex.HostSpec)
---@field match Rex.Matchers
---@field json Rex.Json
---@field log fun(level_or_message: any, message?: any)
---@field ui Rex.Ui
---@field exec Rex.Exec
---@field on fun(event: string, handler: Rex.EventHandler) Handlers run in scripts.
rex = {}

--- Script-only additions. In a script, use `local script = rex --[[@as Rex.Script]]`.
---@class Rex.Script: Rex
---@field args Rex.Args
---@field session_id? string
---@field block_id? string
---@field wait fun(event: string, filter_or_seconds?: Rex.WaitFilter|number, seconds?: number): Rex.Args?, Rex.Context|string
---@field sleep fun(seconds: number)
---@field stop fun(code?: integer)
---@field after fun(seconds: number, callback: fun(ctx: Rex.Context)): Rex.Timer
---@field every fun(seconds: number, callback: fun(ctx: Rex.Context)): Rex.Timer
