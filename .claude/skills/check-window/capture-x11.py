# Saves what the window of the program shows, from inside Linux: capture-x11.py <picture.png>. Needs only libX11.
import ctypes as c, struct, sys, zlib
X=c.CDLL("libX11.so.6"); V=c.c_void_p; L=c.c_ulong
X.XOpenDisplay.restype=V; X.XDefaultRootWindow.argtypes=[V]; X.XDefaultRootWindow.restype=L
d=X.XOpenDisplay(None); root=X.XDefaultRootWindow(d)
X.XQueryTree.argtypes=[V,L,c.POINTER(L),c.POINTER(L),c.POINTER(c.POINTER(L)),c.POINTER(c.c_uint)]
X.XFetchName.argtypes=[V,L,c.POINTER(c.c_char_p)]
X.XGetGeometry.argtypes=[V,L,c.POINTER(L)]+[c.POINTER(c.c_int)]*2+[c.POINTER(c.c_uint)]*4
class I(c.Structure): _fields_=[("w",c.c_int),("h",c.c_int),("xo",c.c_int),("f",c.c_int),("data",V),("bo",c.c_int),("bu",c.c_int),("bb",c.c_int),("bp",c.c_int),("depth",c.c_int),("bpl",c.c_int),("bpp",c.c_int)]
X.XGetImage.argtypes=[V,L,c.c_int,c.c_int,c.c_uint,c.c_uint,L,c.c_int]; X.XGetImage.restype=c.POINTER(I)
def walk(w):
    n=c.c_char_p(); X.XFetchName(d,w,c.byref(n))
    if n.value and n.value.endswith(b"geotiffy"): return w  # "town - geotiffy" with a project
    r,p,k,m=L(),L(),c.POINTER(L)(),c.c_uint()
    X.XQueryTree(d,w,c.byref(r),c.byref(p),c.byref(k),c.byref(m))
    for i in range(m.value):
        f=walk(k[i])
        if f: return f
w=walk(root)
if not w: sys.exit("no window")
r=L(); x,y=c.c_int(),c.c_int(); W,H,b,D=[c.c_uint() for _ in range(4)]
X.XGetGeometry(d,w,c.byref(r),c.byref(x),c.byref(y),c.byref(W),c.byref(H),c.byref(b),c.byref(D))
i=X.XGetImage(d,w,0,0,W.value,H.value,0xffffffff,2).contents
raw=c.string_at(i.data,i.bpl*i.h); out=bytearray()
for row in range(i.h):
    l=raw[row*i.bpl:row*i.bpl+i.w*4]; o=bytearray(i.w*3); o[0::3]=l[2::4]; o[1::3]=l[1::4]; o[2::3]=l[0::4]; out+=b"\0"+o
def ch(t,x): return struct.pack(">I",len(x))+t+x+struct.pack(">I",zlib.crc32(t+x))
open(sys.argv[1],"wb").write(b"\x89PNG\r\n\x1a\n"+ch(b"IHDR",struct.pack(">IIBBBBB",i.w,i.h,8,2,0,0,0))+ch(b"IDAT",zlib.compress(bytes(out)))+ch(b"IEND",b""))
print("saved",i.w,i.h)
