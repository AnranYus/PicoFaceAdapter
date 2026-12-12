#include "win_min.h"

extern "C" {
    int _fltused = 1;
    typedef void FILE;
    int   _vsnprintf(char*, size_t, const char*, va_list);
    int   _snprintf(char*, size_t, const char*, ...);
    int   printf(const char*, ...);
    int   vprintf(const char*, va_list);
    int   fprintf(FILE*, const char*, ...);
    int   vfprintf(FILE*, const char*, va_list);
    FILE* fopen(const char*, const char*);
    int   fflush(FILE*);
    int   fclose(FILE*);
    int   fputs(const char*, FILE*);
    int   fputc(int, FILE*);
    void* malloc(size_t);
    void* realloc(void*, size_t);
    void  free(void*);
    void* memcpy(void*, const void*, size_t);
    void* memset(void*, int, size_t);
    int   memcmp(const void*, const void*, size_t);
    int   strcmp(const char*, const char*);
    size_t strlen(const char*);
}

static const char* kProxyPipe = "\\\\.\\pipe\\pico_connect_pipe_proxy";
static const char* kRealPipe  = "\\\\.\\pipe\\pico_connect_pipe";

static volatile LONG g_stop = 0;
static CRITICAL_SECTION g_logCs;
static FILE* g_logFile = nullptr;

static void Log(const char* fmt, ...) {
    EnterCriticalSection(&g_logCs);
    SYSTEMTIME st;
    GetLocalTime(&st);
    char prefix[32];
    _snprintf(prefix, sizeof(prefix), "[%02u:%02u:%02u.%03u] ",
              st.wHour, st.wMinute, st.wSecond, st.wMilliseconds);

    va_list ap;
    va_start(ap, fmt);
    printf("%s", prefix);
    vprintf(fmt, ap);
    printf("\n");
    fflush(nullptr);
    va_end(ap);

    if (g_logFile) {
        va_start(ap, fmt);
        fprintf(g_logFile, "%s", prefix);
        vfprintf(g_logFile, fmt, ap);
        fprintf(g_logFile, "\n");
        fflush(g_logFile);
        va_end(ap);
    }
    LeaveCriticalSection(&g_logCs);
}

static bool ReadExactOv(HANDLE h, uint8_t* dst, size_t len, HANDLE ev, volatile LONG* alive) {
    size_t got = 0;
    while (got < len) {
        ResetEvent(ev);
        OVERLAPPED ov;
        memset(&ov, 0, sizeof(ov));
        ov.hEvent = ev;
        DWORD n = 0;
        BOOL ok = ReadFile(h, dst + got, (DWORD)(len - got), &n, &ov);
        if (!ok) {
            DWORD err = GetLastError();
            if (err == ERROR_IO_PENDING) {
                while (true) {
                    DWORD w = WaitForSingleObject(ev, 200);
                    if (w == WAIT_OBJECT_0) break;
                    if (g_stop || (alive && !*alive)) {
                        CancelIoEx(h, &ov);
                        return false;
                    }
                }
                if (!GetOverlappedResult(h, &ov, &n, FALSE)) return false;
            } else {
                return false;
            }
        }
        if (n == 0) return false;
        got += n;
    }
    return true;
}

static bool WriteAllOv(HANDLE h, const uint8_t* src, size_t len, HANDLE ev) {
    size_t sent = 0;
    while (sent < len) {
        ResetEvent(ev);
        OVERLAPPED ov;
        memset(&ov, 0, sizeof(ov));
        ov.hEvent = ev;
        DWORD n = 0;
        BOOL ok = WriteFile(h, src + sent, (DWORD)(len - sent), &n, &ov);
        if (!ok) {
            DWORD err = GetLastError();
            if (err == ERROR_IO_PENDING) {
                if (!GetOverlappedResult(h, &ov, &n, TRUE)) return false;
            } else {
                return false;
            }
        }
        if (n == 0) return false;
        sent += n;
    }
    return true;
}

struct PbSlice { const uint8_t* p; size_t len; };

static bool ReadVarint(const uint8_t*& p, const uint8_t* end, uint64_t& out) {
    out = 0;
    int shift = 0;
    while (p < end && shift < 64) {
        uint8_t b = *p++;
        out |= uint64_t(b & 0x7F) << shift;
        if (!(b & 0x80)) return true;
        shift += 7;
    }
    return false;
}

static bool NextPbField(const uint8_t*& p, const uint8_t* end, uint32_t& fn, uint32_t& wt,
                        uint64_t& vi, PbSlice& bs, uint32_t& f32, uint64_t& f64) {
    if (p >= end) return false;
    uint64_t tag = 0;
    if (!ReadVarint(p, end, tag)) return false;
    fn = (uint32_t)(tag >> 3);
    wt = (uint32_t)(tag & 7);
    if (wt == 0) return ReadVarint(p, end, vi);
    if (wt == 1) { if ((size_t)(end - p) < 8) return false; memcpy(&f64, p, 8); p += 8; return true; }
    if (wt == 2) {
        uint64_t ln = 0;
        if (!ReadVarint(p, end, ln) || ln > (uint64_t)(end - p)) return false;
        bs.p = p; bs.len = (size_t)ln; p += ln; return true;
    }
    if (wt == 5) { if ((size_t)(end - p) < 4) return false; memcpy(&f32, p, 4); p += 4; return true; }
    return false;
}

static float BitsToFloat(uint32_t u) { float f = 0; memcpy(&f, &u, 4); return f; }

struct Vec3 { float x, y, z; bool present; };
struct Quat { float x, y, z, w; bool present; };

static Vec3 ParseVec3(PbSlice s) {
    Vec3 v = {0, 0, 0, true};
    const uint8_t* p = s.p; const uint8_t* end = s.p + s.len;
    uint32_t fn, wt, f32; uint64_t vi, f64; PbSlice bs;
    while (NextPbField(p, end, fn, wt, vi, bs, f32, f64)) {
        if (wt == 5) {
            if (fn == 1) v.x = BitsToFloat(f32);
            else if (fn == 2) v.y = BitsToFloat(f32);
            else if (fn == 3) v.z = BitsToFloat(f32);
        }
    }
    return v;
}

static Quat ParseQuat(PbSlice s) {
    Quat q = {0, 0, 0, 0, true};
    const uint8_t* p = s.p; const uint8_t* end = s.p + s.len;
    uint32_t fn, wt, f32; uint64_t vi, f64; PbSlice bs;
    while (NextPbField(p, end, fn, wt, vi, bs, f32, f64)) {
        if (wt == 5) {
            if (fn == 1) q.x = BitsToFloat(f32);
            else if (fn == 2) q.y = BitsToFloat(f32);
            else if (fn == 3) q.z = BitsToFloat(f32);
            else if (fn == 4) q.w = BitsToFloat(f32);
        }
    }
    return q;
}

struct EyePico {
    int32_t l_status, r_status, c_status;
    Vec3 l_pos, r_pos, c_pos;
    Vec3 l_vec, r_vec, c_vec;
    float l_open, r_open;
    float l_pupil, r_pupil;
    Vec3 l_canthus, r_canthus;
    Vec3 fov_dir;
    int32_t fov_state;
    Vec3 l_pupil_pos, r_pupil_pos;
    int32_t img_w, img_h;
};

static EyePico ParseEyePico(PbSlice s) {
    EyePico e;
    memset(&e, 0, sizeof(e));
    const uint8_t* p = s.p; const uint8_t* end = s.p + s.len;
    uint32_t fn, wt, f32; uint64_t vi, f64; PbSlice bs;
    while (NextPbField(p, end, fn, wt, vi, bs, f32, f64)) {
        switch (fn) {
            case 1: e.l_status = (int32_t)vi; break;
            case 2: e.r_status = (int32_t)vi; break;
            case 3: e.c_status = (int32_t)vi; break;
            case 4: if (wt == 2) e.l_pos = ParseVec3(bs); break;
            case 5: if (wt == 2) e.r_pos = ParseVec3(bs); break;
            case 6: if (wt == 2) e.c_pos = ParseVec3(bs); break;
            case 7: if (wt == 2) e.l_vec = ParseVec3(bs); break;
            case 8: if (wt == 2) e.r_vec = ParseVec3(bs); break;
            case 9: if (wt == 2) e.c_vec = ParseVec3(bs); break;
            case 10: if (wt == 5) e.l_open = BitsToFloat(f32); break;
            case 11: if (wt == 5) e.r_open = BitsToFloat(f32); break;
            case 12: if (wt == 5) e.l_pupil = BitsToFloat(f32); break;
            case 13: if (wt == 5) e.r_pupil = BitsToFloat(f32); break;
            case 14: if (wt == 2) e.l_canthus = ParseVec3(bs); break;
            case 15: if (wt == 2) e.r_canthus = ParseVec3(bs); break;
            case 16: if (wt == 2) e.fov_dir = ParseVec3(bs); break;
            case 17: e.fov_state = (int32_t)vi; break;
            case 18: if (wt == 2) e.l_pupil_pos = ParseVec3(bs); break;
            case 19: if (wt == 2) e.r_pupil_pos = ParseVec3(bs); break;
            case 20: e.img_w = (int32_t)vi; break;
            case 21: e.img_h = (int32_t)vi; break;
        }
    }
    return e;
}

struct EyeStats {
    uint64_t count;
    uint64_t tFirstMs;
    float lPupilMin, lPupilMax, rPupilMin, rPupilMax;
    float lOpenMin, lOpenMax, rOpenMin, rOpenMax;
    int64_t lastTs;
};

static void DecodeAndLogEyeEvent(PbSlice contents, EyeStats& st) {
    int64_t ts = 0;
    bool khrAvail = false, picoAvail = false, has2d = false;
    Vec3 khrPos = {}; Quat khrRot = {};
    EyePico ep; memset(&ep, 0, sizeof(ep));
    float g2d[4] = {};

    const uint8_t* p = contents.p; const uint8_t* end = contents.p + contents.len;
    uint32_t fn, wt, f32; uint64_t vi, f64; PbSlice bs;
    while (NextPbField(p, end, fn, wt, vi, bs, f32, f64)) {
        if (fn == 1 && wt == 0) ts = (int64_t)vi;
        else if (fn == 1001 && wt == 0) khrAvail = (vi != 0);
        else if (fn == 1002 && wt == 2) {
            const uint8_t* kp = bs.p; const uint8_t* ke = bs.p + bs.len;
            uint32_t kfn, kwt, kf32; uint64_t kvi, kf64; PbSlice kbs;
            while (NextPbField(kp, ke, kfn, kwt, kvi, kbs, kf32, kf64)) {
                if (kfn == 1 && kwt == 2) khrPos = ParseVec3(kbs);
                else if (kfn == 2 && kwt == 2) khrRot = ParseQuat(kbs);
            }
        } else if (fn == 2001 && wt == 0) picoAvail = (vi != 0);
        else if (fn == 2003 && wt == 2) ep = ParseEyePico(bs);
        else if (fn == 2004 && wt == 2) {
            has2d = true;
            const uint8_t* gp = bs.p; const uint8_t* ge = bs.p + bs.len;
            uint32_t gfn, gwt, gf32; uint64_t gvi, gf64; PbSlice gbs;
            while (NextPbField(gp, ge, gfn, gwt, gvi, gbs, gf32, gf64)) {
                if (gwt == 5 && gfn >= 1 && gfn <= 4) g2d[gfn - 1] = BitsToFloat(gf32);
            }
        }
    }

    uint64_t nowMs = GetTickCount64();
    if (st.count == 0) st.tFirstMs = nowMs;
    st.count++;

    if (picoAvail) {
        if (ep.l_pupil < st.lPupilMin) st.lPupilMin = ep.l_pupil;
        if (ep.l_pupil > st.lPupilMax) st.lPupilMax = ep.l_pupil;
        if (ep.r_pupil < st.rPupilMin) st.rPupilMin = ep.r_pupil;
        if (ep.r_pupil > st.rPupilMax) st.rPupilMax = ep.r_pupil;
        if (ep.l_open < st.lOpenMin) st.lOpenMin = ep.l_open;
        if (ep.l_open > st.lOpenMax) st.lOpenMax = ep.l_open;
        if (ep.r_open < st.rOpenMin) st.rOpenMin = ep.r_open;
        if (ep.r_open > st.rOpenMax) st.rOpenMax = ep.r_open;
    }

    double dtMs = (st.lastTs && ts > st.lastTs) ? (double)(ts - st.lastTs) / 1e6 : 0.0;
    st.lastTs = ts;

    if (st.count <= 20) {
        char hexbuf[200];
        size_t hlen = contents.len < 48 ? contents.len : 48;
        int hp = 0;
        for (size_t i = 0; i < hlen && hp < 190; ++i) {
            hp += _snprintf(hexbuf + hp, sizeof(hexbuf) - hp, "%02x ", contents.p[i]);
        }
        hexbuf[hp] = 0;
        Log("EYE #%llu (len=%zu, dt=%.2fms) ts=%lld khr=%d pico=%d 2d=%d raw=[%s]",
            st.count, contents.len, dtMs, (long long)ts, (int)khrAvail, (int)picoAvail, (int)has2d, hexbuf);
        if (picoAvail) {
            Log("  status: L=0x%x R=0x%x C=0x%x | open: L=%.4f R=%.4f | pupil: L=%.4f R=%.4f",
                ep.l_status, ep.r_status, ep.c_status, ep.l_open, ep.r_open, ep.l_pupil, ep.r_pupil);
            Log("  gazeVec: L=(%.4f,%.4f,%.4f) R=(%.4f,%.4f,%.4f) C=(%.4f,%.4f,%.4f)",
                ep.l_vec.x, ep.l_vec.y, ep.l_vec.z,
                ep.r_vec.x, ep.r_vec.y, ep.r_vec.z,
                ep.c_vec.x, ep.c_vec.y, ep.c_vec.z);
            Log("  gazePos: L=(%.3f,%.3f,%.3f) R=(%.3f,%.3f,%.3f) | pupilPos: L=(%.2f,%.2f) R=(%.2f,%.2f) img=%dx%d",
                ep.l_pos.x, ep.l_pos.y, ep.l_pos.z,
                ep.r_pos.x, ep.r_pos.y, ep.r_pos.z,
                ep.l_pupil_pos.x, ep.l_pupil_pos.y, ep.r_pupil_pos.x, ep.r_pupil_pos.y,
                ep.img_w, ep.img_h);
            Log("  canthus: L=(%.4f,%.4f) R=(%.4f,%.4f) | fovState=%d fovDir=(%.4f,%.4f,%.4f)",
                ep.l_canthus.x, ep.l_canthus.y, ep.r_canthus.x, ep.r_canthus.y,
                ep.fov_state, ep.fov_dir.x, ep.fov_dir.y, ep.fov_dir.z);
        }
        if (khrAvail) {
            Log("  KHR: pos=(%.4f,%.4f,%.4f) rot=(%.4f,%.4f,%.4f,%.4f)",
                khrPos.x, khrPos.y, khrPos.z, khrRot.x, khrRot.y, khrRot.z, khrRot.w);
        }
        if (has2d) {
            Log("  2D: L=(%.4f,%.4f) R=(%.4f,%.4f)", g2d[0], g2d[1], g2d[2], g2d[3]);
        }
    } else if (st.count % 90 == 0) {
        double sec = (double)(nowMs - st.tFirstMs) / 1000.0;
        double hz = sec > 0.05 ? (double)(st.count - 1) / sec : 0.0;
        Log("EYE SUMMARY #%llu (%.1f Hz): pupil L=[%.4f..%.4f] R=[%.4f..%.4f] open L=[%.3f..%.3f] R=[%.3f..%.3f] cur L_vec=(%.3f,%.3f,%.3f) R_vec=(%.3f,%.3f,%.3f)",
            st.count, hz,
            st.lPupilMin, st.lPupilMax, st.rPupilMin, st.rPupilMax,
            st.lOpenMin, st.lOpenMax, st.rOpenMin, st.rOpenMax,
            ep.l_vec.x, ep.l_vec.y, ep.l_vec.z,
            ep.r_vec.x, ep.r_vec.y, ep.r_vec.z);
    }
}

static bool ParseEventMessage(const uint8_t* data, size_t len, PbSlice& eventType, PbSlice& contents) {
    eventType = { nullptr, 0 };
    contents  = { nullptr, 0 };
    const uint8_t* p = data;
    const uint8_t* end = data + len;
    uint32_t fn, wt, f32; uint64_t vi, f64; PbSlice bs;
    while (NextPbField(p, end, fn, wt, vi, bs, f32, f64)) {
        if (fn == 2 && wt == 2) eventType = bs;
        else if (fn == 3 && wt == 2) contents = bs;
    }
    return eventType.p != nullptr && eventType.len > 0;
}

static bool SliceEq(PbSlice s, const char* lit) {
    size_t n = strlen(lit);
    return s.len == n && memcmp(s.p, lit, n) == 0;
}

struct SeenTable {
    char names[64][96];
    int  count;
    bool AddIfNew(PbSlice s) {
        for (int i = 0; i < count; ++i) {
            if (SliceEq(s, names[i])) return false;
        }
        if (count < 64) {
            size_t n = s.len < 95 ? s.len : 95;
            memcpy(names[count], s.p, n);
            names[count][n] = '\0';
            count++;
        }
        return true;
    }
};

static const uint8_t kEnableEyeTrackingFrame[40] = {
    0x00, 0x00, 0x00, 0x00, 0x23,
    0x27, 0xd3,
    0x12, 0x1b,
    'C','h','a','n','g','e','E','y','e','T','r','a','c','k','i','n','g',
    'S','t','a','t','e','E','v','e','n','t',
    0x1a, 0x02,
    0x08, 0x01
};

struct SessionCtx {
    int sessionId;
    HANDLE hClient;
    HANDLE hServer;
    CRITICAL_SECTION srvWriteCs;
    volatile LONG alive;
    volatile LONG injected;
    HANDLE evReadCli, evWriteCli, evReadSrv, evWriteSrv;
    uint64_t c2sFrames, s2cFrames, poseFrames, eyeFrames;
};

static void InjectEnable(SessionCtx* ctx, const char* reason) {
    EnterCriticalSection(&ctx->srvWriteCs);
    bool ok = WriteAllOv(ctx->hServer, kEnableEyeTrackingFrame, sizeof(kEnableEyeTrackingFrame), ctx->evWriteSrv);
    LeaveCriticalSection(&ctx->srvWriteCs);
    Log("[S%d] INJECTED ChangeEyeTrackingStateEvent(true) [%s]: ok=%d", ctx->sessionId, reason, (int)ok);
}

static DWORD WINAPI C2SThread(LPVOID param) {
    SessionCtx* ctx = (SessionCtx*)param;
    size_t cap = 65536;
    uint8_t* buf = (uint8_t*)malloc(cap);
    SeenTable seen; memset(&seen, 0, sizeof(seen));

    while (ctx->alive && !g_stop) {
        uint8_t hdr[5];
        if (!ReadExactOv(ctx->hClient, hdr, 5, ctx->evReadCli, &ctx->alive)) break;
        uint32_t plen = (uint32_t(hdr[1]) << 24) | (uint32_t(hdr[2]) << 16) |
                        (uint32_t(hdr[3]) << 8)  | uint32_t(hdr[4]);
        if (plen == 0 || plen > 0x2000000) {
            Log("[S%d][C->S] Invalid len=%u ch=%u", ctx->sessionId, plen, hdr[0]);
            break;
        }
        if (5 + plen > cap) {
            cap = 5 + plen;
            buf = (uint8_t*)realloc(buf, cap);
        }
        memcpy(buf, hdr, 5);
        if (!ReadExactOv(ctx->hClient, buf + 5, plen, ctx->evReadCli, &ctx->alive)) break;

        uint8_t mtype = buf[5] >> 4;
        if (mtype == 3 && plen > 1) {
            const uint8_t* p = buf + 6; const uint8_t* end = buf + 5 + plen;
            uint32_t fn, wt, f32, cmdId = 0, reqId = 0; uint64_t vi, f64; PbSlice bs;
            while (NextPbField(p, end, fn, wt, vi, bs, f32, f64)) {
                if (fn == 1 && wt == 0) cmdId = (uint32_t)vi;
                else if (fn == 2 && wt == 0) reqId = (uint32_t)vi;
            }
            Log("[S%d][C->S] kRequest cmd_id=%u req_id=%u len=%u", ctx->sessionId, cmdId, reqId, plen);
        } else if (mtype == 2 && plen >= 2) {
            uint16_t cmdId = (uint16_t(buf[5] & 0x0F) << 8) | buf[6];
            if (cmdId == 2003) {
                PbSlice et, ct;
                if (ParseEventMessage(buf + 7, plen - 2, et, ct) && seen.AddIfNew(et)) {
                    char tmp[96]; size_t n = et.len < 95 ? et.len : 95; memcpy(tmp, et.p, n); tmp[n] = 0;
                    Log("[S%d][C->S] First seen event: %s (len=%zu)", ctx->sessionId, tmp, ct.len);
                }
            }
        }

        EnterCriticalSection(&ctx->srvWriteCs);
        bool ok = WriteAllOv(ctx->hServer, buf, 5 + plen, ctx->evWriteSrv);
        LeaveCriticalSection(&ctx->srvWriteCs);
        if (!ok) break;
        ctx->c2sFrames++;
    }
    ctx->alive = 0;
    CancelIoEx(ctx->hServer, nullptr);
    free(buf);
    return 0;
}

static DWORD WINAPI S2CThread(LPVOID param) {
    SessionCtx* ctx = (SessionCtx*)param;
    size_t cap = 65536;
    uint8_t* buf = (uint8_t*)malloc(cap);
    SeenTable seen; memset(&seen, 0, sizeof(seen));
    EyeStats eyeStats = { 0, 0, 1e9f, -1e9f, 1e9f, -1e9f, 1e9f, -1e9f, 1e9f, -1e9f, 0 };
    uint64_t tInjectMs = 0;
    bool retried = false;

    while (ctx->alive && !g_stop) {
        uint8_t hdr[5];
        if (!ReadExactOv(ctx->hServer, hdr, 5, ctx->evReadSrv, &ctx->alive)) break;
        uint32_t plen = (uint32_t(hdr[1]) << 24) | (uint32_t(hdr[2]) << 16) |
                        (uint32_t(hdr[3]) << 8)  | uint32_t(hdr[4]);
        if (plen == 0 || plen > 0x2000000) {
            Log("[S%d][S->C] Invalid len=%u ch=%u", ctx->sessionId, plen, hdr[0]);
            break;
        }
        if (5 + plen > cap) {
            cap = 5 + plen;
            buf = (uint8_t*)realloc(buf, cap);
        }
        memcpy(buf, hdr, 5);
        if (!ReadExactOv(ctx->hServer, buf + 5, plen, ctx->evReadSrv, &ctx->alive)) break;

        bool strip = false;
        uint8_t mtype = buf[5] >> 4;
        if (mtype == 2 && plen >= 2) {
            uint16_t cmdId = (uint16_t(buf[5] & 0x0F) << 8) | buf[6];
            if (cmdId == 2003) {
                PbSlice et, ct;
                if (ParseEventMessage(buf + 7, plen - 2, et, ct)) {
                    if (seen.AddIfNew(et)) {
                        char tmp[96]; size_t n = et.len < 95 ? et.len : 95; memcpy(tmp, et.p, n); tmp[n] = 0;
                        Log("[S%d][S->C] First seen event: %s (len=%zu)", ctx->sessionId, tmp, ct.len);
                    }
                    if (SliceEq(et, "EyeTrackingDataEvent")) {
                        strip = true;
                        ctx->eyeFrames++;
                        DecodeAndLogEyeEvent(ct, eyeStats);
                    } else if (SliceEq(et, "DevicePoseEvent")) {
                        ctx->poseFrames++;
                        if (ctx->poseFrames == 30 && !ctx->injected) {
                            ctx->injected = 1;
                            Log("[S%d] Before injection: eyeFrames=%llu", ctx->sessionId, ctx->eyeFrames);
                            InjectEnable(ctx, "after 30 DevicePoseEvent");
                            eyeStats = { 0, 0, 1e9f, -1e9f, 1e9f, -1e9f, 1e9f, -1e9f, 1e9f, -1e9f, 0 };
                            tInjectMs = GetTickCount64();
                        } else if (ctx->injected && !retried && eyeStats.count == 0) {
                            if (GetTickCount64() - tInjectMs >= 4000) {
                                retried = true;
                                InjectEnable(ctx, "retry after 4s with 0 post-inject eye frames");
                            }
                        }
                    }
                }
            }
        } else if (mtype == 4 && plen > 1) {
            Log("[S%d][S->C] kResponse len=%u", ctx->sessionId, plen);
        } else if (mtype == 3 && plen > 1) {
            const uint8_t* p = buf + 6; const uint8_t* end = buf + 5 + plen;
            uint32_t fn, wt, f32, cmdId = 0; uint64_t vi, f64; PbSlice bs;
            while (NextPbField(p, end, fn, wt, vi, bs, f32, f64)) {
                if (fn == 1 && wt == 0) cmdId = (uint32_t)vi;
            }
            Log("[S%d][S->C] kRequest cmd_id=%u len=%u", ctx->sessionId, cmdId, plen);
        }

        if (!strip) {
            if (!WriteAllOv(ctx->hClient, buf, 5 + plen, ctx->evWriteCli)) break;
        }
        ctx->s2cFrames++;
    }
    ctx->alive = 0;
    CancelIoEx(ctx->hClient, nullptr);
    Log("[S%d] Session ended: C->S=%llu S->C=%llu Pose=%llu EyeStripped=%llu",
        ctx->sessionId, ctx->c2sFrames, ctx->s2cFrames, ctx->poseFrames, ctx->eyeFrames);
    free(buf);
    return 0;
}

struct WorkerArg { HANDLE hClient; int sid; };

static DWORD WINAPI SessionWorker(LPVOID param) {
    WorkerArg* wa = (WorkerArg*)param;
    HANDLE hClient = wa->hClient;
    int sid = wa->sid;
    free(wa);

    Log("[S%d] Client connected to proxy pipe, opening real pipe %s", sid, kRealPipe);
    HANDLE hServer = CreateFileA(kRealPipe, GENERIC_READ | GENERIC_WRITE, 0, nullptr,
                                 OPEN_EXISTING, FILE_FLAG_OVERLAPPED, nullptr);
    if (hServer == INVALID_HANDLE_VALUE) {
        Log("[S%d] Failed to open real pipe (err=%lu)", sid, GetLastError());
        DisconnectNamedPipe(hClient);
        CloseHandle(hClient);
        return 0;
    }
    Log("[S%d] Upstream real pipe connected (hClient=%p, hServer=%p)", sid, hClient, hServer);

    SessionCtx* ctx = (SessionCtx*)malloc(sizeof(SessionCtx));
    memset(ctx, 0, sizeof(SessionCtx));
    ctx->sessionId = sid;
    ctx->hClient = hClient;
    ctx->hServer = hServer;
    ctx->alive = 1;
    InitializeCriticalSection(&ctx->srvWriteCs);
    ctx->evReadCli  = CreateEventA(nullptr, TRUE, FALSE, nullptr);
    ctx->evWriteCli = CreateEventA(nullptr, TRUE, FALSE, nullptr);
    ctx->evReadSrv  = CreateEventA(nullptr, TRUE, FALSE, nullptr);
    ctx->evWriteSrv = CreateEventA(nullptr, TRUE, FALSE, nullptr);

    HANDLE t1 = CreateThread(nullptr, 0, C2SThread, ctx, 0, nullptr);
    HANDLE t2 = CreateThread(nullptr, 0, S2CThread, ctx, 0, nullptr);
    WaitForSingleObject(t1, 0xFFFFFFFFUL);
    WaitForSingleObject(t2, 0xFFFFFFFFUL);
    CloseHandle(t1);
    CloseHandle(t2);

    CloseHandle(ctx->evReadCli);
    CloseHandle(ctx->evWriteCli);
    CloseHandle(ctx->evReadSrv);
    CloseHandle(ctx->evWriteSrv);
    DeleteCriticalSection(&ctx->srvWriteCs);
    DisconnectNamedPipe(hClient);
    CloseHandle(hClient);
    CloseHandle(hServer);
    free(ctx);
    return 0;
}

static BOOL WINAPI ConsoleHandler(DWORD ctrlType) {
    if (ctrlType == CTRL_C_EVENT || ctrlType == CTRL_BREAK_EVENT || ctrlType == CTRL_CLOSE_EVENT) {
        g_stop = 1;
        return TRUE;
    }
    return FALSE;
}

extern "C" void mainCRTStartup(void) {
    InitializeCriticalSection(&g_logCs);
    SetConsoleCtrlHandler(ConsoleHandler, TRUE);

    const char* logPath = "c:\\Users\\Anran\\Documents\\src\\pico-face-adapter\\probe\\probe_result.log";
    g_logFile = fopen(logPath, "w");
    Log("pico_pipe_proxy starting. Listening on %s -> %s (log=%s)", kProxyPipe, kRealPipe, logPath);

    int sessionId = 0;
    while (!g_stop) {
        HANDLE hPipe = CreateNamedPipeA(
            kProxyPipe,
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            0x200000, 0x200000, 5000, nullptr);
        if (hPipe == INVALID_HANDLE_VALUE) {
            Log("CreateNamedPipeA failed (err=%lu)", GetLastError());
            Sleep(500);
            continue;
        }
        HANDLE evConn = CreateEventA(nullptr, TRUE, FALSE, nullptr);
        OVERLAPPED ov;
        memset(&ov, 0, sizeof(ov));
        ov.hEvent = evConn;
        BOOL ok = ConnectNamedPipe(hPipe, &ov);
        bool connected = false;
        if (ok) {
            connected = true;
        } else {
            DWORD err = GetLastError();
            if (err == ERROR_PIPE_CONNECTED) {
                connected = true;
            } else if (err == ERROR_IO_PENDING) {
                while (!g_stop) {
                    DWORD w = WaitForSingleObject(evConn, 200);
                    if (w == WAIT_OBJECT_0) {
                        DWORD dummy = 0;
                        connected = (GetOverlappedResult(hPipe, &ov, &dummy, FALSE) != FALSE);
                        break;
                    }
                }
                if (!connected) CancelIoEx(hPipe, &ov);
            }
        }
        CloseHandle(evConn);

        if (connected) {
            WorkerArg* wa = (WorkerArg*)malloc(sizeof(WorkerArg));
            wa->hClient = hPipe;
            wa->sid = ++sessionId;
            HANDLE ht = CreateThread(nullptr, 0, SessionWorker, wa, 0, nullptr);
            if (ht) CloseHandle(ht);
        } else {
            CloseHandle(hPipe);
        }
    }

    Log("Shutting down proxy...");
    Sleep(300);
    if (g_logFile) fclose(g_logFile);
    ExitProcess(0);
}
