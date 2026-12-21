// Sample simultaneous dedicated resident and committed bytes for a Windows process tree.
// Snapshot identity and counters only. Never read memory contents or window captions.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

public static class ConversationPeak {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    struct Entry {
        public uint size, count, pid;
        public UIntPtr heap;
        public uint module, threads, parent, priority, flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=260)] public string name;
    }
    [DllImport("kernel32")] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
    [DllImport("kernel32", CharSet=CharSet.Unicode)] static extern bool Process32FirstW(IntPtr snapshot, ref Entry entry);
    [DllImport("kernel32", CharSet=CharSet.Unicode)] static extern bool Process32NextW(IntPtr snapshot, ref Entry entry);
    [DllImport("kernel32")] static extern IntPtr OpenProcess(uint access, bool inherit, uint id);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32")] static extern bool K32GetProcessMemoryInfo(IntPtr h,[In,Out] ulong[] buffer, int size);

    [DllImport("kernel32")] static extern bool GetProcessIoCounters(IntPtr h,[In,Out] ulong[] buffer);
    public static Task Sample(int root, string dest, CancellationToken stop) {
        if(IntPtr.Size != 8) throw new PlatformNotSupportedException();
        return Task.Run(() => {
            using var log=new StreamWriter(dest);
            log.WriteLine("us,pid,parent,name,privateKiB,commitKiB,read,write");
            var m=new ulong[12];
            var tree=new HashSet<uint>();
            var rows=new List<Entry>();
            while(!stop.IsCancellationRequested){
                var clock=Stopwatch.StartNew();
                var snap=CreateToolhelp32Snapshot(2,0);
                if(snap==new IntPtr(-1))throw new InvalidOperationException("No process snapshot");
                rows.Clear(); tree.Clear(); tree.Add((uint)root);
                Entry e=new Entry { size=(uint)Marshal.SizeOf<Entry>() };
                try {
                    if(!Process32FirstW(snap,ref e)) throw new InvalidOperationException("Empty process snapshot");
                    do {rows.Add(e);} while(Process32NextW(snap,ref e));
                } finally {CloseHandle(snap);}
                bool added;
                do {
                    added=false;
                    foreach(var row in rows) if(tree.Contains(row.parent)) added |= tree.Add(row.pid);
                } while(added);
                long us=(DateTime.UtcNow.Ticks-621355968000000000L)/10;
                foreach(var row in rows){
                    if(!tree.Contains(row.pid)) continue;
                    var h=OpenProcess(0x1000,false,row.pid);
                    if(h==IntPtr.Zero) continue;
                    try{
                        m[0]=96;
                        if(!K32GetProcessMemoryInfo(h,m,96)) continue;
                        var c=new ulong[6];GetProcessIoCounters(h,c);log.WriteLine($"{us},{row.pid},{row.parent},{row.name.Replace(',','_')},{m[10]/1024},{m[9]/1024},{c[3]/1024},{c[4]/1024}");
                    }finally{ CloseHandle(h); }
                }
                if(stop.WaitHandle.WaitOne(Math.Max(1,25-(int)clock.ElapsedMilliseconds))) break;
            }
        });
    }
}