-- Log every NES register and mapper access between two NMI entries with Mesen2, one line each:
--   R|W <address, 4 hex digits> <value, 2 hex digits> clk=<masterClock at the access>
-- NESER's side is `timing_trace io <rom> --from-nmi A --to-nmi B`; diff the two with
-- scripts/diff_timing_traces.py, which names the first access whose value differs (nr-bxlv).
-- The accesses are the ones NESER logs (src/platform/timing_trace.rs, is_io_access): reads of
-- $2000-$401F, writes to $2000-$5FFF and $8000-$FFFF. NMI entries are counted as in
-- mesen2_exec_trace.lua.
--   TRACE_OUT       output file (required, absolute)
--   TRACE_FROM_NMI  first entry to trace from (required; 0 traces from power-on)
--   TRACE_TO_NMI    entry to stop at, not traced (default TRACE_FROM_NMI + 1)
-- NES only. Requires "AllowIoOsAccess": true in Mesen2's settings.json.

if io == nil or os == nil then
  print('ERROR: Lua file access is off; set "AllowIoOsAccess": true in Mesen2\'s settings.json'
    .. " (see scripts/reference_capture/README.md)")
  emu.stop(1)
  return
end

local from = tonumber(os.getenv("TRACE_FROM_NMI") or "")
local to = tonumber(os.getenv("TRACE_TO_NMI") or "") or (from and from + 1)
local out = io.open(os.getenv("TRACE_OUT") or "", "w")
if from == nil or out == nil or to <= from then
  print("ERROR: set TRACE_OUT to a writable absolute path, TRACE_FROM_NMI, and TRACE_TO_NMI above it")
  emu.stop(1)
  return
end

local function nmiHandler()
  return emu.read(0xFFFA, emu.memType.nesMemory) | (emu.read(0xFFFB, emu.memType.nesMemory) << 8)
end

local entries = 0
local armed = false
local handler = nil
local handlerCallback = nil
local tracing = false
-- emu.stop() is not immediate: callbacks keep firing for a while after it.
local done = false

local function log(kind, address, value)
  if done or not tracing then return end
  out:write(string.format("%s %04X %02X clk=%d\n", kind, address, value & 0xFF, emu.getState().masterClock))
end

local function onRead(address, value) log("R", address, value) end
local function onWrite(address, value) log("W", address, value) end

local function startTracing()
  tracing = true
  emu.addMemoryCallback(onRead, emu.callbackType.read, 0x2000, 0x401F)
  emu.addMemoryCallback(onWrite, emu.callbackType.write, 0x2000, 0x5FFF)
  emu.addMemoryCallback(onWrite, emu.callbackType.write, 0x8000, 0xFFFF)
end

local function finish()
  done = true
  out:close()
  print("SAVED " .. os.getenv("TRACE_OUT"))
  emu.stop(0)
end

-- The handler's first instruction: counts the entry, opens the window at `from` and closes it
-- at `to`.
local function onHandler(address)
  if done or not armed then return end
  armed = false
  entries = entries + 1
  if entries >= to then return finish() end
  if entries == from then startTracing() end
end

emu.addEventCallback(function()
  local address = nmiHandler()
  if address ~= handler then
    if handlerCallback ~= nil then
      emu.removeMemoryCallback(handlerCallback, emu.callbackType.exec, handler)
    end
    handler = address
    handlerCallback = emu.addMemoryCallback(onHandler, emu.callbackType.exec, handler)
  end
  armed = true
end, emu.eventType.nmi)

if from == 0 then startTracing() end
