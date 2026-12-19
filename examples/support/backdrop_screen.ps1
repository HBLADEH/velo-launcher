Add-Type -AssemblyName System.Windows.Forms
if (-not ('RecallScreen' -as [type])) {
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class RecallScreen {
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, int msg, int vk, int data);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr z, int x,int y,int w,int height,int flags);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    delegate bool Callback(IntPtr h, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback visit, IntPtr data);
    public struct Rect { public int Left,Top,Right,Bottom; }
    public static IntPtr Find(int pid) {
        IntPtr result = IntPtr.Zero;
        EnumWindows((h,data) => {
            int owner; Rect rect;
            GetWindowThreadProcessId(h, out owner);
            if(owner == pid && IsWindowVisible(h) && GetWindowRect(h, out rect)
                && rect.Right-rect.Left > 500 && rect.Bottom-rect.Top > 300) {
                result=h; return false;
            }
            return true;
        }, IntPtr.Zero);
        return result;
    }
    [DllImport("kernel32.dll")] static extern void GetSystemTimePreciseAsFileTime(out long t);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h,IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleBitmap(IntPtr dc,int w,int h);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc,IntPtr obj);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr obj);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern int GetPixel(IntPtr dc,int x,int y);
    [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr dc,int x,int y,int w,int h,IntPtr src,int sx,int sy,uint rop);
    public struct Sample { public long Time; public int Header,Body,Marker,Edit,Selection,Ink; public long Sent; public bool Visible; }
    [DllImport("user32.dll")] static extern int MapVirtualKeyW(int code, int type);
    public static void Key(IntPtr hwnd,int vk) {
        int code = 1 | (MapVirtualKeyW(vk,0)<<16);
        if (vk==38 || vk==40) code |= 1<<24; // extended arrows, not keypad keys
        if(!PostMessageW(hwnd,256,vk,code) || !PostMessageW(hwnd,257,vk,code | unchecked((int)0xc0000000)))
            throw new InvalidOperationException("Cannot post test key");
    }
    public static Sample[] Capture(IntPtr hwnd) { return Capture(hwnd,310,0,0,false); }
    public static Sample[] Capture(IntPtr hwnd,int ms,int vk,int delay,bool launcher) {
        Rect r;
        if(!GetWindowRect(hwnd,out r)) throw new InvalidOperationException("Lost probe");
        int x = r.Left+(r.Right-r.Left)*15/100, height = r.Bottom-r.Top;
        int width = 1;
        if(launcher) {
            x = r.Left+(r.Right-r.Left)*108/840;
            width = r.Left+(r.Right-r.Left)/2 - x + 1;
        }
        var samples = new List<Sample>();
        long sent=0;
        IntPtr screen=GetDC(IntPtr.Zero), dc=CreateCompatibleDC(screen);
        IntPtr bitmap=CreateCompatibleBitmap(screen,width,height), old=SelectObject(dc,bitmap);
        try {
            var clock=System.Diagnostics.Stopwatch.StartNew();
            while(clock.ElapsedMilliseconds < ms) {
                if(vk != 0 && sent==0 && clock.ElapsedMilliseconds >= delay) {
                    GetSystemTimePreciseAsFileTime(out sent);
                    Key(hwnd,vk);
                }
                // One blit keeps all three landmarks on the same composited image.
                if(!BitBlt(dc,0,0,width,height,screen,x,r.Top,0x00CC0020)) throw new InvalidOperationException("BitBlt");
                int a,b,c,edit=0,selection=0,ink=0;
                if(launcher) {
                    a=GetPixel(dc,width-1,height*40/540);
                    b=GetPixel(dc,width-1,height*81/540);
                    c=GetPixel(dc,width-1,height*532/540);
                    edit=GetPixel(dc,width-1,height*504/540);
                    selection=GetPixel(dc,width-1,height*111/540);
                    // Hash the search field's first glyphs in memory. No images are retained.
                    for(int row=37;row<=43;row+=2)
                        for(int col=2;col<=42;col+=2)
                            ink=unchecked(ink*31+GetPixel(dc,col*(r.Right-r.Left)/840,row*height/540));
                } else {
                    a=GetPixel(dc,0,height/25); b=GetPixel(dc,0,height/2); c=GetPixel(dc,0,height*91/100);
                }
                long now; GetSystemTimePreciseAsFileTime(out now);
                if(a<0 || b<0 || c<0) throw new InvalidOperationException("GetPixel");
                samples.Add(new Sample {Time=now,Header=a,Body=b,Marker=c,Edit=edit,Selection=selection,Ink=ink,Sent=sent,Visible=launcher && IsWindowVisible(hwnd)});
            }
        } finally {
            SelectObject(dc,old); DeleteObject(bitmap); DeleteDC(dc); ReleaseDC(IntPtr.Zero,screen);
        }
        return samples.ToArray();
    }
}
'@
}

function Wait-Desktop([int]$Milliseconds) {
    $until = [Environment]::TickCount64 + $Milliseconds
    do {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 8
    } while ([Environment]::TickCount64 -lt $until)
}
