-- rexjump: jump between Rex sessions and panes, with a live preview.
-- https://github.com/victorvf/rexjump — expects the binary at ~/.local/bin/rexjump (`make install`).

local terminal = "com.superlogical.terminal"

-- The floating layer running rexjump in this session, if one is open.
local function rexjump_layer(session_id)
  local view = rex.call("session.view", { session_id = session_id })
  for _, w in ipairs(view and view.windows or {}) do
    for _, layer in ipairs(w.layers or {}) do
      if layer.kind ~= "tiled" then
        for _, b in ipairs(layer.blocks or {}) do
          local p = rex.block.call(terminal, "process", { block_id = b.block_id })
          if p and p.foreground and p.foreground.name == "rexjump" then
            return layer.layer_id
          end
        end
      end
    end
  end
end

rex.action{
  name = "rexjump",
  title = "rexjump: Jump to Session or Pane…",
  description = "Lists every session and its panes with a live preview, then goes to the chosen one.",
  category = "Session",
  keywords = "session pane switch jump preview choose tree tmux rexjump",
  run = function(ctx)
    -- Pressed again while it's open: close it instead of opening another.
    local open = rexjump_layer(ctx.session_id)
    if open then
      rex.call("session.close_layer", { session_id = ctx.session_id, layer_id = open })
      return
    end
    local _, err = rex.session.new_layer{
      bounds = { 0.05, 0.08, 0.9, 0.84 },
      layout = rex.layout.block{
        flavor = "com.superlogical.terminal.shell",
        options = {
          command = {
            os.getenv("HOME") .. "/.local/bin/rexjump",
            "--origin", ctx.block_id or "",
            "--client", ctx.client_id or "",
          },
        },
      },
      focus = true,
    }
    if err then rex.log("error", "rexjump: " .. tostring(err)) end
  end,
}

-- Cmd+J opens it, and closes it when it's open.
rex.bind("cmd+j", "rexjump")
