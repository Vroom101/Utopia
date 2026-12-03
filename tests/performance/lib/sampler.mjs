import { spawn } from 'node:child_process';
import { aggregate, descendants } from './tree.mjs';

// Process-tree memory/CPU sampler for Windows. One PowerShell process polls Toolhelp32 snapshot + Process counters at a nominal
// fixed interval and prints one JSON line per poll. This is POLLING: processes that live shorter than the
// effective interval can be missed, so peak values are LOWER BOUNDS. The effective cadence is recorded.
const SCRIPT = (intervalMs, rootPid) => `
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Snap {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
  struct PE { public uint dwSize, cntUsage, th32ProcessID; public IntPtr th32DefaultHeapID; public uint th32ModuleID, cntThreads, th32ParentProcessID; public int pcPriClassBase; public uint dwFlags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=260)] public string szExeFile; }
  [DllImport("kernel32.dll")] static extern IntPtr CreateToolhelp32Snapshot(uint f, uint p);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern bool Process32First(IntPtr h, ref PE e);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern bool Process32Next(IntPtr h, ref PE e);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  public static Dictionary<uint,uint> Parents() {
    var d = new Dictionary<uint,uint>(); IntPtr h = CreateToolhelp32Snapshot(2, 0); var e = new PE(); e.dwSize = (uint)Marshal.SizeOf(typeof(PE));
    if (Process32First(h, ref e)) { do { d[e.th32ProcessID] = e.th32ParentProcessID; } while (Process32Next(h, ref e)); }
    CloseHandle(h); return d; }
}
"@
$root = [uint32]${rootPid}
$sw = [System.Diagnostics.Stopwatch]::StartNew()
while ($true) {
  $t = $sw.Elapsed.TotalMilliseconds
  $par = [Snap]::Parents()
  $tree = New-Object 'System.Collections.Generic.HashSet[uint32]'
  if ($par.ContainsKey($root)) { [void]$tree.Add($root) }
  do { $n = $tree.Count; foreach ($kv in $par.GetEnumerator()) { if ($tree.Contains($kv.Value) -and $kv.Key -ne $kv.Value) { [void]$tree.Add($kv.Key) } } } while ($tree.Count -ne $n)
  $rows = foreach ($id in $tree) { try { $p = [System.Diagnostics.Process]::GetProcessById([int]$id); '{0},{1},{2},{3},{4}' -f $id, $par[$id], $p.WorkingSet64, $p.TotalProcessorTime.Ticks, $p.PeakWorkingSet64 } catch { } }
  [Console]::Out.WriteLine(($t.ToString([cultureinfo]::InvariantCulture)) + '|' + ($rows -join ';'))
  [Console]::Out.Flush()
  Start-Sleep -Milliseconds ${intervalMs}
}`;

export function parseSampleLine(line, rootPid) {
  const [t, body] = line.split('|');
  if (body === undefined) return null;
  const table = body.split(';').filter(Boolean).map((s) => {
    const [pid, ppid, ws, cpu100ns, peak] = s.split(',').map(Number);
    return { pid, ppid, workingSetBytes: ws, cpuSeconds: cpu100ns / 1e7, peakWorkingSetBytes: peak };
  });
  const keep = new Set(descendants(table, rootPid));
  return { tMs: Number(t), rows: table.filter(r => keep.has(r.pid)) };
}

export function startSampler(rootPid, { intervalMs = 200 } = {}) {
  if (process.platform !== 'win32') throw new Error('sampler is Windows-only');
  const ps = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', SCRIPT(intervalMs, rootPid)], { stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  const samples = [];
  let buf = '';
  let stderr = '';
  ps.stdout.on('data', (d) => {
    buf += d.toString();
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const s = parseSampleLine(buf.slice(0, i).trim(), rootPid);
      buf = buf.slice(i + 1);
      if (s) samples.push(s);
    }
  });
  ps.stderr.on('data', (d) => { stderr += d.toString(); });
  return {
    async stop() {
      ps.kill();
      await new Promise((r) => ps.once('close', r));
      const times = samples.map(s => s.tMs);
      const gaps = times.slice(1).map((t, i) => t - times[i]);
      return {
        samples, stderr: stderr.slice(0, 500),
        nominalIntervalMs: intervalMs,
        effectiveMeanIntervalMs: gaps.length ? gaps.reduce((a, b) => a + b, 0) / gaps.length : null,
        ...aggregate(samples.filter(s => s.rows.length > 0)),
      };
    },
  };
}
