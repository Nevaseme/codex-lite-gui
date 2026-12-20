// Read address classifications only, never process memory contents. Windows x64.
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Collections.Generic;
using System.ComponentModel;

public static class LiteFootprint {
    public static string LargeRegions { get; private set; }
    [StructLayout(LayoutKind.Sequential)]
    struct Region {
        public ulong start, origin;
        public uint initial, alignment;
        public ulong size;
        public uint state, protection, type, padding;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Page { public ulong address, attributes; }
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern IntPtr OpenProcess(uint rights,bool inherit,int pid);
    [DllImport("kernel32.dll")]
    static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern UIntPtr VirtualQueryEx(IntPtr h,ulong address,out Region r,UIntPtr size);
    [DllImport("psapi.dll",SetLastError=true)]
    static extern bool QueryWorkingSetEx(IntPtr h,[In,Out]Page[] pages,uint length);
    [DllImport("user32.dll")]
    static extern bool IsIconic(IntPtr w);

    public static double[] Sample(Process p, IntPtr window) {
        if (IntPtr.Size!=8 || p.HasExited ||
            !(p.ProcessName=="codex-lite-gui" || p.ProcessName=="codex-session" || p.ProcessName=="codex"))
            throw new InvalidOperationException("Expected an x64 Lite test process");
        if (window!=IntPtr.Zero && IsIconic(window)) throw new InvalidOperationException("Minimized");
        IntPtr handle=OpenProcess(0x0400,false,p.Id);
        if(handle==IntPtr.Zero) throw new Win32Exception();
        try {
            var pages=new Page[8192];
            var counter=new long[7];
            var categories=new int[pages.Length];
            var buckets=new int[pages.Length];
            var regions=new List<long>();
            var sizes=new List<ulong>();
            int n=0;
            ulong stride=(ulong)Environment.SystemPageSize;
            Action flush=()=>{
                if(n==0) return;
                if(!QueryWorkingSetEx(handle,pages,(uint)(16*n))) throw new Win32Exception();
                for(int j=0;j<n;j++){
                    ulong bits=pages[j].attributes;
                    if((bits&1)==0) continue;
                    if((bits&0x8000)!=0) {counter[5]++;continue;}
                    counter[0]++;
                    counter[categories[j]]++;
                    if(categories[j]==3) regions[buckets[j]]++;
                }
                n=0;
            };
            Region r;
            for(ulong cursor=0;VirtualQueryEx(handle,cursor,out r,(UIntPtr)48)!=UIntPtr.Zero;){
                if (r.size==0 || r.start+r.size<=cursor) throw new InvalidOperationException();
                cursor=r.start+r.size;
                if(r.state!=0x1000) continue;
                int category=r.type==0x1000000?1:r.type==0x40000?2:r.size>=1048576?3:4;
                counter[6]+=(long)(r.size/stride);
                if(category==3){ regions.Add(0); sizes.Add(r.size); }
                for(ulong a=r.start; a<cursor; a+=stride){
                    pages[n].address=a;pages[n].attributes=0;
                    buckets[n]=regions.Count-1;
                    categories[n++]=category;
                    if(n==pages.Length) flush();
                }
            }
            flush();
            var result=new List<string>();
            for(int i=0;i<regions.Count;i++)
                if(regions[i]>0) result.Add((sizes[i]/1024)+"/"+(regions[i]*(long)stride/1024));
            LargeRegions=string.Join(" ",result);
            return Array.ConvertAll(counter,x=>Math.Round(x*(double)stride/1048576d,3));
        } finally { CloseHandle(handle); }
    }
}
