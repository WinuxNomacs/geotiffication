# Asks the window named geotiffy to close, as a window manager does. Needs only libX11.
import ctypes as c, sys
X=c.CDLL("libX11.so.6"); V=c.c_void_p; L=c.c_ulong
X.XOpenDisplay.restype=V; X.XDefaultRootWindow.argtypes=[V]; X.XDefaultRootWindow.restype=L
X.XQueryTree.argtypes=[V,L,c.POINTER(L),c.POINTER(L),c.POINTER(c.POINTER(L)),c.POINTER(c.c_uint)]
X.XFetchName.argtypes=[V,L,c.POINTER(c.c_char_p)]
X.XInternAtom.argtypes=[V,c.c_char_p,c.c_int]; X.XInternAtom.restype=L
d=X.XOpenDisplay(None); root=X.XDefaultRootWindow(d)
def walk(w):
    n=c.c_char_p(); X.XFetchName(d,w,c.byref(n))
    if n.value==b"geotiffy": return w
    r,p,k,m=L(),L(),c.POINTER(L)(),c.c_uint()
    X.XQueryTree(d,w,c.byref(r),c.byref(p),c.byref(k),c.byref(m))
    for i in range(m.value):
        f=walk(k[i])
        if f: return f
w=walk(root)
if not w: sys.exit("no window")
class E(c.Structure): _fields_=[("type",c.c_int),("serial",L),("send_event",c.c_int),("display",V),("window",L),("message_type",L),("format",c.c_int),("data",c.c_long*5)]
class U(c.Union): _fields_=[("e",E),("pad",c.c_long*24)]
u=U(); e=u.e; e.type=33; e.window=w; e.message_type=X.XInternAtom(d,b"WM_PROTOCOLS",0); e.format=32
e.data[0]=X.XInternAtom(d,b"WM_DELETE_WINDOW",0)
X.XSendEvent.argtypes=[V,L,c.c_int,c.c_long,c.POINTER(U)]
X.XSendEvent(d,w,0,0,c.byref(u)); X.XFlush.argtypes=[V]; X.XFlush(d); print("asked to close")
