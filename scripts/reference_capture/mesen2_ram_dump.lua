-- Dump the NES's CPU RAM at each NMI entry with Mesen2, one line per entry:
--   nmi=<n> clk=<masterClock before the handler's first opcode fetch> ram=<$0000-$07FF, hex>
-- NESER's side is `timing_trace ram <rom>`; diff the two with scripts/diff_timing_traces.py,
-- which names the first RAM address that differs (nr-bxlv). The first frame whose game state
-- differs is often well before the first picture that does (nr-046).
--   TRACE_OUT   output file (required, absolute)
--   TRACE_NMIS  entries to dump (default 3600, a minute of NTSC play)
-- NES only. Requires "AllowIoOsAccess": true in Mesen2's settings.json.

if io == nil or os == nil then
  print('ERROR: Lua file access is off; set "AllowIoOsAccess": true in Mesen2\'s settings.json'
    .. " (see scripts/reference_capture/README.md)")
  emu.stop(1)
  return
end

local wanted = tonumber(os.getenv("TRACE_NMIS") or "3600")
local out = io.open(os.getenv("TRACE_OUT") or "", "w")
if out == nil or wanted == nil then
  print("ERROR: set TRACE_OUT to a writable absolute path, and TRACE_NMIS to a number")
  emu.stop(1)
  return
end

local function nmiHandler()
  return emu.read(0xFFFA, emu.memType.nesMemory) | (emu.read(0xFFFB, emu.memType.nesMemory) << 8)
end

local entries = 0
local armed = false
local handler = nil
local callback = nil
-- emu.stop() is not immediate: callbacks keep firing for a while after it.
local done = false

-- emu.read is a debugger read: no side effects, and the RAM as the handler's first opcode
-- fetch is about to see it, which is where NESER samples.
local function dumpRam()
  local bytes = {}
  for address = 0, 0x7FF do
    bytes[#bytes + 1] = string.format("%02X", emu.read(address, emu.memType.nesMemory))
  end
  return table.concat(bytes)
end

local function onHandler()
  if done or not armed then return end
  armed = false
  entries = entries + 1
  out:write(string.format("nmi=%d clk=%d ram=%s\n", entries, emu.getState().masterClock, dumpRam()))
  if entries >= wanted then
    done = true
    out:close()
    print("SAVED " .. os.getenv("TRACE_OUT"))
    emu.stop(0)
  end
end

emu.addEventCallback(function()
  local address = nmiHandler()
  if address ~= handler then
    if callback ~= nil then emu.removeMemoryCallback(callback, emu.callbackType.exec, handler) end
    handler = address
    callback = emu.addMemoryCallback(onHandler, emu.callbackType.exec, handler)
  end
  armed = true
end, emu.eventType.nmi)
