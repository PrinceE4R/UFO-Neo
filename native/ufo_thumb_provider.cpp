// UFO - Neo Windows Explorer IThumbnailProvider Shell Extension (ufo_neo_thumb.dll)
// Blender / PowerToys-style isolated, zero-process-spawning thumbnail provider:
// - Runs strictly inside Windows' isolated dllhost.exe surrogate (NO DisableProcessIsolation).
// - Implements IInitializeWithStream (primary) + IInitializeWithItem / IInitializeWithFile fallbacks.
// - Renders Images, SVGs, Docs, PowerPoint, Excel/CSV/ODS, PDF (hayro), 3D meshes, and STEP/IGES/DXF
//   wireframes in-memory via Rust `ufo_render_thumbnail_bgra`.
// - Extracts Video frames in-memory via built-in Windows Media Foundation (software-only, zero ffmpeg).
// - Zero CreateProcessW, zero temp files, zero registry writes.
// CLSID: {7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5501}

#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#define WIN32_LEAN_AND_MEAN

#include <windows.h>
#include <shlobj.h>
#include <shlwapi.h>
#include <shobjidl.h>
#include <thumbcache.h>
#include <propsys.h>
#include <propvarutil.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <new>
#include <stdint.h>
#include <string>
#include <vector>

#ifdef _MSC_VER
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "gdi32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "shlwapi.lib")
#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "propsys.lib")
#pragma comment(lib, "mfplat.lib")
#pragma comment(lib, "mfreadwrite.lib")
#pragma comment(lib, "mfuuid.lib")
#pragma comment(lib, "ws2_32.lib")
#pragma comment(lib, "userenv.lib")
#pragma comment(lib, "bcrypt.lib")
#pragma comment(lib, "ntdll.lib")
#pragma comment(lib, "synchronization.lib")
#endif

extern "C" int32_t ufo_render_thumbnail_bgra(
    const uint8_t* data,
    size_t len,
    const char* ext_utf8,
    uint32_t dim,
    uint8_t* out_bgra,
    size_t out_cap
);

extern "C" int32_t ufo_render_video_frame_bgra(
    const uint8_t* frame_bgra,
    uint32_t fw,
    uint32_t fh,
    const char* ext_utf8,
    uint32_t dim,
    uint8_t* out_bgra,
    size_t out_cap
);

// Modular per-category CLSIDs so each DLL runs isolated in its own dllhost.exe surrogate.
#if defined(UFO_THUMB_MODULE_3D)
// ufo_thumb_3d.dll -> {7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5511}
static const CLSID CLSID_UfoNeoThumbProvider = {
    0x7f4b2c91, 0x5e8a, 0x4d31, {0x9b, 0x6f, 0x8e, 0x2d, 0x1a, 0x4c, 0x55, 0x11}
};
#elif defined(UFO_THUMB_MODULE_MEDIA)
// ufo_thumb_media.dll -> {7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5512}
static const CLSID CLSID_UfoNeoThumbProvider = {
    0x7f4b2c91, 0x5e8a, 0x4d31, {0x9b, 0x6f, 0x8e, 0x2d, 0x1a, 0x4c, 0x55, 0x12}
};
#elif defined(UFO_THUMB_MODULE_DOCS)
// ufo_thumb_docs.dll -> {7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5513}
static const CLSID CLSID_UfoNeoThumbProvider = {
    0x7f4b2c91, 0x5e8a, 0x4d31, {0x9b, 0x6f, 0x8e, 0x2d, 0x1a, 0x4c, 0x55, 0x13}
};
#else
// Legacy fallback -> {7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5501}
static const CLSID CLSID_UfoNeoThumbProvider = {
    0x7f4b2c91, 0x5e8a, 0x4d31, {0x9b, 0x6f, 0x8e, 0x2d, 0x1a, 0x4c, 0x55, 0x01}
};
#endif

// Strict per-module allowlist. Formats with native OS thumbnailers (png/jpg/webp/gif/bmp/ico/mp4/mov/wmv/avi/exe/dll)
// are deliberately excluded so Windows Explorer always falls back to the OS default.
static bool IsExtensionHandledByModule(const std::string& ext) {
    if (ext.empty()) return true; // stream-only callers without filename
#if defined(UFO_THUMB_MODULE_3D)
    static const char* kExts[] = {
        "glb", "gltf", "obj", "stl", "3mf", "ply", "fbx", "3ds", "dae",
        "off", "vrm", "usd", "usdz", "step", "stp", "p21", "iges", "igs",
        "brep", "dxf", "dwg", "splat", "spz", "ksplat"
    };
#elif defined(UFO_THUMB_MODULE_MEDIA)
    static const char* kExts[] = {
        "svg", "svgz", "eps", "ai",
        "exr", "hdr", "psd", "ora", "kra", "tga", "dds", "qoi", "ppm", "pgm", "pbm", "pnm",
        "mkv", "webm", "flv",
        "mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma", "aiff"
    };
#elif defined(UFO_THUMB_MODULE_DOCS)
    static const char* kExts[] = {
        "pdf", "epub",
        "docx", "docm", "dotx", "dotm", "odt", "fodt",
        "pptx", "pptm", "ppsx", "potx", "odp", "otp", "key",
        "xlsx", "xlsm", "xltx", "xltm", "ods", "ots", "fods", "csv", "tsv",
        "txt", "md", "markdown", "mdx", "rst", "tex", "rtf", "org", "adoc",
        "rs", "py", "js", "ts", "tsx", "jsx", "c", "cpp", "h", "hpp", "java", "go", "cs", "sh", "ps1", "sql",
        "json", "yaml", "yml", "toml", "xml", "ini", "cfg", "conf", "log",
        "html", "htm", "css", "scss",
        "ttf", "otf", "woff", "woff2",
        "zip", "7z", "rar", "tar", "gz", "xz", "zst"
    };
#else
    return true;
#endif
    for (const char* e : kExts) {
        if (ext == e) return true;
    }
    return false;
}

static constexpr size_t MAX_STREAM_BYTES = 48ULL * 1024ULL * 1024ULL;
static HINSTANCE g_hInst = nullptr;
static LONG g_cDllRef = 0;

static std::string ExtractExtUtf8(const std::wstring& pathOrName) {
    size_t slash = pathOrName.find_last_of(L"\\/");
    size_t dot = pathOrName.find_last_of(L'.');
    if (dot == std::wstring::npos || (slash != std::wstring::npos && dot < slash)) {
        return "";
    }
    std::wstring wext = pathOrName.substr(dot + 1);
    if (wext.empty() || wext.size() > 16) return "";
    int needed = WideCharToMultiByte(CP_UTF8, 0, wext.data(), (int)wext.size(), nullptr, 0, nullptr, nullptr);
    if (needed <= 0) return "";
    std::string out((size_t)needed, '\0');
    WideCharToMultiByte(CP_UTF8, 0, wext.data(), (int)wext.size(), &out[0], needed, nullptr, nullptr);
    for (char& c : out) {
        if (c >= 'A' && c <= 'Z') c = (char)(c - 'A' + 'a');
    }
    return out;
}

static bool IsVideoExt(const std::string& ext) {
    static const char* kVideoExts[] = {
        "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "asf", "flv",
        "mpg", "mpeg", "3gp", "3g2", "mts", "m2ts", "mp4v"
    };
    for (const char* v : kVideoExts) {
        if (ext == v) return true;
    }
    return false;
}

// Software-only Media Foundation frame extractor (zero ffmpeg, zero GPU driver risk, streams multi-GB videos).
static bool TryGrabVideoFrameMF(
    IStream* pstream,
    const std::wstring& filePath,
    uint32_t& outW,
    uint32_t& outH,
    std::vector<uint8_t>& outBgra
) {
    outW = 0;
    outH = 0;
    outBgra.clear();

    if (FAILED(MFStartup(MF_VERSION, MFSTARTUP_LITE))) {
        return false;
    }

    bool ok = false;
    IMFAttributes* pAttrs = nullptr;
    IMFByteStream* pByteStream = nullptr;
    IMFSourceReader* pReader = nullptr;
    IMFMediaType* pTargetType = nullptr;
    IMFMediaType* pActualType = nullptr;

    do {
        if (FAILED(MFCreateAttributes(&pAttrs, 1))) break;
        // Enable CPU video processing (NV12/YUY2 -> RGB32); deliberately skip hardware transforms.
        pAttrs->SetUINT32(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, TRUE);

        HRESULT hr = E_FAIL;
        if (pstream) {
            LARGE_INTEGER zero = {};
            pstream->Seek(zero, STREAM_SEEK_SET, nullptr);
            if (SUCCEEDED(MFCreateMFByteStreamOnStream(pstream, &pByteStream))) {
                hr = MFCreateSourceReaderFromByteStream(pByteStream, pAttrs, &pReader);
            }
        }
        if (FAILED(hr) && !filePath.empty()) {
            hr = MFCreateSourceReaderFromURL(filePath.c_str(), pAttrs, &pReader);
        }
        if (FAILED(hr) || !pReader) break;

        pReader->SetStreamSelection((DWORD)MF_SOURCE_READER_ALL_STREAMS, FALSE);
        if (FAILED(pReader->SetStreamSelection((DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, TRUE))) {
            break;
        }

        if (FAILED(MFCreateMediaType(&pTargetType))) break;
        pTargetType->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
        pTargetType->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_RGB32);
        if (FAILED(pReader->SetCurrentMediaType((DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, nullptr, pTargetType))) {
            break;
        }

        if (FAILED(pReader->GetCurrentMediaType((DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, &pActualType))) {
            break;
        }

        UINT32 srcW = 0, srcH = 0;
        if (FAILED(MFGetAttributeSize(pActualType, MF_MT_FRAME_SIZE, &srcW, &srcH)) ||
            srcW == 0 || srcH == 0 || srcW > 8192 || srcH > 8192) {
            break;
        }

        LONG defaultStride = 0;
        UINT32 uStride = 0;
        if (SUCCEEDED(pActualType->GetUINT32(MF_MT_DEFAULT_STRIDE, &uStride))) {
            defaultStride = (LONG)uStride;
        } else {
            defaultStride = (LONG)(srcW * 4);
        }
        bool bottomUp = defaultStride < 0;
        LONG absStride = bottomUp ? -defaultStride : defaultStride;
        if (absStride < (LONG)(srcW * 4)) absStride = (LONG)(srcW * 4);

        // Seek gently past intro black frame when duration is known.
        PROPVARIANT varDur;
        PropVariantInit(&varDur);
        LONGLONG seekPos = 0;
        if (SUCCEEDED(pReader->GetPresentationAttribute((DWORD)MF_SOURCE_READER_MEDIASOURCE, MF_PD_DURATION, &varDur))) {
            if (varDur.vt == VT_UI8 && varDur.uhVal.QuadPart > 0) {
                LONGLONG quarter = (LONGLONG)(varDur.uhVal.QuadPart / 4);
                seekPos = quarter < 10000000LL ? quarter : 10000000LL; // <= 1.0 sec
            }
            PropVariantClear(&varDur);
        }
        if (seekPos > 0) {
            PROPVARIANT varPos;
            PropVariantInit(&varPos);
            varPos.vt = VT_I8;
            varPos.hVal.QuadPart = seekPos;
            pReader->SetCurrentPosition(GUID_NULL, varPos);
            PropVariantClear(&varPos);
        }

        // Compute bounded thumbnail dimensions (<= 384px max side) to keep memory tiny.
        uint32_t dstW = srcW;
        uint32_t dstH = srcH;
        const uint32_t maxSide = 384;
        if (dstW > maxSide || dstH > maxSide) {
            if (dstW >= dstH) {
                dstH = (uint32_t)((uint64_t)srcH * maxSide / srcW);
                dstW = maxSide;
            } else {
                dstW = (uint32_t)((uint64_t)srcW * maxSide / srcH);
                dstH = maxSide;
            }
            if (dstW == 0) dstW = 1;
            if (dstH == 0) dstH = 1;
        }

        std::vector<uint8_t> candidate((size_t)dstW * (size_t)dstH * 4);
        bool gotAny = false;

        for (int attempt = 0; attempt < 4; attempt++) {
            DWORD streamIdx = 0, flags = 0;
            LONGLONG ts = 0;
            IMFSample* pSample = nullptr;
            hr = pReader->ReadSample((DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, &streamIdx, &flags, &ts, &pSample);
            if (FAILED(hr) || (flags & MF_SOURCE_READERF_ENDOFSTREAM)) {
                if (pSample) pSample->Release();
                break;
            }
            if (!pSample) continue;

            IMFMediaBuffer* pBuf = nullptr;
            if (SUCCEEDED(pSample->ConvertToContiguousBuffer(&pBuf)) && pBuf) {
                BYTE* pRaw = nullptr;
                DWORD rawMax = 0, rawLen = 0;
                if (SUCCEEDED(pBuf->Lock(&pRaw, &rawMax, &rawLen)) && pRaw && rawLen >= (DWORD)absStride * srcH) {
                    uint64_t lumaSum = 0;
                    for (uint32_t dy = 0; dy < dstH; dy++) {
                        uint32_t sy = (uint32_t)((uint64_t)dy * srcH / dstH);
                        if (bottomUp) sy = (srcH - 1) - sy;
                        const BYTE* srcRow = pRaw + (size_t)sy * (size_t)absStride;
                        uint8_t* dstRow = candidate.data() + (size_t)dy * (size_t)dstW * 4;
                        for (uint32_t dx = 0; dx < dstW; dx++) {
                            uint32_t sx = (uint32_t)((uint64_t)dx * srcW / dstW);
                            const BYTE* px = srcRow + (size_t)sx * 4;
                            dstRow[dx * 4 + 0] = px[0];
                            dstRow[dx * 4 + 1] = px[1];
                            dstRow[dx * 4 + 2] = px[2];
                            dstRow[dx * 4 + 3] = 255;
                            lumaSum += (uint64_t)px[0] + px[1] + px[2];
                        }
                    }
                    pBuf->Unlock();
                    gotAny = true;
                    double avgLuma = (double)lumaSum / (double)((size_t)dstW * (size_t)dstH * 3);
                    pBuf->Release();
                    pSample->Release();
                    if (avgLuma >= 10.0) break;
                    continue;
                }
                pBuf->Release();
            }
            pSample->Release();
        }

        if (gotAny) {
            outW = dstW;
            outH = dstH;
            outBgra.swap(candidate);
            ok = true;
        }
    } while (false);

    if (pActualType) pActualType->Release();
    if (pTargetType) pTargetType->Release();
    if (pReader) pReader->Release();
    if (pByteStream) pByteStream->Release();
    if (pAttrs) pAttrs->Release();
    MFShutdown();
    return ok;
}

class UfoThumbProvider final
    : public IInitializeWithStream
    , public IInitializeWithFile
    , public IInitializeWithItem
    , public IThumbnailProvider {
public:
    UfoThumbProvider() : m_cRef(1), m_pStream(nullptr) {
        InterlockedIncrement(&g_cDllRef);
    }

    ~UfoThumbProvider() {
        ClearState();
        InterlockedDecrement(&g_cDllRef);
    }

    // IUnknown
    IFACEMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IThumbnailProvider)) {
            *ppv = static_cast<IThumbnailProvider*>(this);
        } else if (IsEqualIID(riid, IID_IInitializeWithStream)) {
            *ppv = static_cast<IInitializeWithStream*>(this);
        } else if (IsEqualIID(riid, IID_IInitializeWithFile)) {
            *ppv = static_cast<IInitializeWithFile*>(this);
        } else if (IsEqualIID(riid, IID_IInitializeWithItem)) {
            *ppv = static_cast<IInitializeWithItem*>(this);
        } else {
            return E_NOINTERFACE;
        }
        AddRef();
        return S_OK;
    }

    IFACEMETHODIMP_(ULONG) AddRef() override {
        return InterlockedIncrement(&m_cRef);
    }

    IFACEMETHODIMP_(ULONG) Release() override {
        ULONG c = InterlockedDecrement(&m_cRef);
        if (c == 0) delete this;
        return c;
    }

    // IInitializeWithStream (primary — enables full dllhost.exe sandbox isolation)
    IFACEMETHODIMP Initialize(IStream* pstream, DWORD /*grfMode*/) override {
        if (!pstream) return E_INVALIDARG;
        if (m_pStream || !m_filePath.empty()) return HRESULT_FROM_WIN32(ERROR_ALREADY_INITIALIZED);
        m_pStream = pstream;
        m_pStream->AddRef();

        STATSTG stat = {};
        if (SUCCEEDED(pstream->Stat(&stat, STATFLAG_DEFAULT)) && stat.pwcsName) {
            m_extUtf8 = ExtractExtUtf8(stat.pwcsName);
            CoTaskMemFree(stat.pwcsName);
        }
        return S_OK;
    }

    // IInitializeWithFile (fallback)
    IFACEMETHODIMP Initialize(LPCWSTR pszFilePath, DWORD /*grfMode*/) override {
        if (!pszFilePath || !pszFilePath[0]) return E_INVALIDARG;
        if (m_pStream || !m_filePath.empty()) return HRESULT_FROM_WIN32(ERROR_ALREADY_INITIALIZED);
        m_filePath = pszFilePath;
        m_extUtf8 = ExtractExtUtf8(m_filePath);
        return S_OK;
    }

    // IInitializeWithItem (fallback)
    IFACEMETHODIMP Initialize(IShellItem* psi, DWORD /*grfMode*/) override {
        if (!psi) return E_INVALIDARG;
        if (m_pStream || !m_filePath.empty()) return HRESULT_FROM_WIN32(ERROR_ALREADY_INITIALIZED);
        PWSTR pszPath = nullptr;
        HRESULT hr = psi->GetDisplayName(SIGDN_FILESYSPATH, &pszPath);
        if (FAILED(hr) || !pszPath) return E_FAIL;
        m_filePath = pszPath;
        m_extUtf8 = ExtractExtUtf8(m_filePath);
        CoTaskMemFree(pszPath);
        return S_OK;
    }

    // IThumbnailProvider
    IFACEMETHODIMP GetThumbnail(UINT cx, HBITMAP* phbmp, WTS_ALPHATYPE* pdwAlpha) override {
        if (!phbmp || !pdwAlpha) return E_POINTER;
        *phbmp = nullptr;
        *pdwAlpha = WTSAT_UNKNOWN;
        if (!m_pStream && m_filePath.empty()) return E_UNEXPECTED;
        if (!IsExtensionHandledByModule(m_extUtf8)) return E_FAIL;

        UINT dim = cx;
        if (dim < 64) dim = 64;
        if (dim > 512) dim = 512;

        BITMAPINFO bmi = {};
        bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
        bmi.bmiHeader.biWidth = (LONG)dim;
        bmi.bmiHeader.biHeight = -(LONG)dim; // Top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        void* pBits = nullptr;
        HBITMAP hbmp = CreateDIBSection(nullptr, &bmi, DIB_RGB_COLORS, &pBits, nullptr, 0);
        if (!hbmp || !pBits) {
            if (hbmp) DeleteObject(hbmp);
            return E_OUTOFMEMORY;
        }
        const size_t outCap = (size_t)dim * (size_t)dim * 4;

        // 0. Exact METADATA & OPTIONS right-panel preview cache (bit-for-bit match, <0.3ms, zero process spawn).
        if (TryLoadSharedRightPanelPreview(m_pStream, m_filePath, dim, static_cast<uint8_t*>(pBits), outCap)) {
            *phbmp = hbmp;
            *pdwAlpha = WTSAT_ARGB;
            return S_OK;
        }

        // 1. Non-OS-native videos: stream directly via built-in Media Foundation (works on multi-GB files, zero ffmpeg).
        bool isVideo = IsVideoExt(m_extUtf8);
        if (!isVideo && m_extUtf8.empty() && m_pStream) {
            uint8_t head[16] = {};
            ULONG got = 0;
            LARGE_INTEGER zero = {};
            if (SUCCEEDED(m_pStream->Seek(zero, STREAM_SEEK_SET, nullptr)) &&
                SUCCEEDED(m_pStream->Read(head, sizeof(head), &got)) && got >= 12) {
                if ((head[0] == 0x1A && head[1] == 0x45 && head[2] == 0xDF && head[3] == 0xA3) ||
                    (head[0] == 'F' && head[1] == 'L' && head[2] == 'V' && head[3] == 0x01) ||
                    (head[4] == 'f' && head[5] == 't' && head[6] == 'y' && head[7] == 'p') ||
                    (head[0] == 'R' && head[1] == 'I' && head[2] == 'F' && head[3] == 'F' &&
                     head[8] == 'A' && head[9] == 'V' && head[10] == 'I' && head[11] == ' ')) {
                    isVideo = true;
                }
            }
            m_pStream->Seek(zero, STREAM_SEEK_SET, nullptr);
        }
        if (isVideo) {
            uint32_t fw = 0, fh = 0;
            std::vector<uint8_t> frame;
            if (TryGrabVideoFrameMF(m_pStream, m_filePath, fw, fh, frame)) {
                if (ufo_render_video_frame_bgra(frame.data(), fw, fh, m_extUtf8.c_str(), dim, static_cast<uint8_t*>(pBits), outCap) == 0) {
                    *phbmp = hbmp;
                    *pdwAlpha = WTSAT_ARGB;
                    return S_OK;
                }
            }
            // Fallback: styled UFO Neo video card + play icon even for exotic codecs or >16 MB videos.
            const uint8_t dummy = 0;
            if (ufo_render_thumbnail_bgra(&dummy, 1, m_extUtf8.c_str(), dim, static_cast<uint8_t*>(pBits), outCap) == 0) {
                *phbmp = hbmp;
                *pdwAlpha = WTSAT_ARGB;
                return S_OK;
            }
            DeleteObject(hbmp);
            return E_FAIL;
        }

        // 2. All other formats: bounded in-memory read (<= 16 MB) into pure-Rust renderer.
        std::vector<uint8_t> data;
        bool readOk = m_pStream ? ReadBoundedStream(m_pStream, data) : ReadBoundedFile(m_filePath, data);
        if (!readOk || data.empty()) {
            // Still render a clean category badge card for oversized files (>16 MB) rather than failing blank.
            const uint8_t dummy = 0;
            if (!m_extUtf8.empty() &&
                ufo_render_thumbnail_bgra(&dummy, 1, m_extUtf8.c_str(), dim, static_cast<uint8_t*>(pBits), outCap) == 0) {
                *phbmp = hbmp;
                *pdwAlpha = WTSAT_ARGB;
                return S_OK;
            }
            DeleteObject(hbmp);
            return E_FAIL;
        }

        if (ufo_render_thumbnail_bgra(data.data(), data.size(), m_extUtf8.c_str(), dim, static_cast<uint8_t*>(pBits), outCap) != 0) {
            DeleteObject(hbmp);
            return E_FAIL;
        }

        *phbmp = hbmp;
        *pdwAlpha = WTSAT_ARGB;
        return S_OK;
    }

private:
    void ClearState() {
        if (m_pStream) {
            m_pStream->Release();
            m_pStream = nullptr;
        }
        m_filePath.clear();
        m_extUtf8.clear();
    }

    static uint64_t Fnv1aMix(uint64_t h, const uint8_t* data, size_t len) {
    static constexpr uint64_t kPrime = 0x00000100000001b3ULL;
    for (size_t i = 0; i < len; i++) {
        h ^= (uint64_t)data[i];
        h *= kPrime;
    }
    return h;
}

static bool ComputeContentThumbHashHex(IStream* pstream, const std::wstring& filePath, wchar_t outHex[17]) {
    static constexpr uint64_t kChunk = 65536ULL;
    uint64_t h = 0xcbf29ce484222325ULL;
    uint64_t fileLen = 0;
    std::vector<uint8_t> buf(kChunk);

    if (pstream) {
        STATSTG stat = {};
        if (FAILED(pstream->Stat(&stat, STATFLAG_NONAME))) return false;
        fileLen = stat.cbSize.QuadPart;
        uint8_t lenBytes[8];
        for (int i = 0; i < 8; i++) lenBytes[i] = (uint8_t)((fileLen >> (i * 8)) & 0xFF);
        h = Fnv1aMix(h, lenBytes, 8);

        LARGE_INTEGER zero = {};
        if (FAILED(pstream->Seek(zero, STREAM_SEEK_SET, nullptr))) return false;
        ULONG headWant = (ULONG)(fileLen < kChunk ? fileLen : kChunk);
        size_t got = 0;
        while (got < headWant) {
            ULONG n = 0;
            if (FAILED(pstream->Read(buf.data() + got, headWant - (ULONG)got, &n)) || n == 0) break;
            got += n;
        }
        h = Fnv1aMix(h, buf.data(), got);

        if (fileLen > kChunk) {
            LARGE_INTEGER tailPos = {};
            tailPos.QuadPart = (LONGLONG)(fileLen - kChunk);
            if (SUCCEEDED(pstream->Seek(tailPos, STREAM_SEEK_SET, nullptr))) {
                got = 0;
                while (got < kChunk) {
                    ULONG n = 0;
                    if (FAILED(pstream->Read(buf.data() + got, (ULONG)(kChunk - got), &n)) || n == 0) break;
                    got += n;
                }
                h = Fnv1aMix(h, buf.data(), got);
            }
        }
        pstream->Seek(zero, STREAM_SEEK_SET, nullptr);
    } else if (!filePath.empty()) {
        HANDLE hFile = CreateFileW(
            filePath.c_str(), GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr
        );
        if (hFile == INVALID_HANDLE_VALUE) return false;
        LARGE_INTEGER fsz = {};
        if (!GetFileSizeEx(hFile, &fsz) || fsz.QuadPart < 0) {
            CloseHandle(hFile);
            return false;
        }
        fileLen = (uint64_t)fsz.QuadPart;
        uint8_t lenBytes[8];
        for (int i = 0; i < 8; i++) lenBytes[i] = (uint8_t)((fileLen >> (i * 8)) & 0xFF);
        h = Fnv1aMix(h, lenBytes, 8);

        DWORD headWant = (DWORD)(fileLen < kChunk ? fileLen : kChunk);
        size_t got = 0;
        while (got < headWant) {
            DWORD n = 0;
            if (!ReadFile(hFile, buf.data() + got, headWant - (DWORD)got, &n, nullptr) || n == 0) break;
            got += n;
        }
        h = Fnv1aMix(h, buf.data(), got);

        if (fileLen > kChunk) {
            LARGE_INTEGER tailPos = {};
            tailPos.QuadPart = (LONGLONG)(fileLen - kChunk);
            if (SetFilePointerEx(hFile, tailPos, nullptr, FILE_BEGIN)) {
                got = 0;
                while (got < kChunk) {
                    DWORD n = 0;
                    if (!ReadFile(hFile, buf.data() + got, (DWORD)(kChunk - got), &n, nullptr) || n == 0) break;
                    got += n;
                }
                h = Fnv1aMix(h, buf.data(), got);
            }
        }
        CloseHandle(hFile);
    } else {
        return false;
    }

    static const wchar_t kHex[] = L"0123456789abcdef";
    for (int i = 0; i < 16; i++) {
        outHex[15 - i] = kHex[(h >> (i * 4)) & 0xF];
    }
    outHex[16] = L'\0';
    return true;
}

static bool TryLoadSharedRightPanelPreview(
    IStream* pstream,
    const std::wstring& filePath,
    uint32_t dim,
    uint8_t* outBgra,
    size_t outCap
) {
    if (!outBgra || outCap < (size_t)dim * (size_t)dim * 4) return false;
    wchar_t hashHex[17] = {};
    if (!ComputeContentThumbHashHex(pstream, filePath, hashHex)) return false;

    std::wstring cachePath;
    PWSTR pLow = nullptr;
    if (SUCCEEDED(SHGetKnownFolderPath(FOLDERID_LocalAppDataLow, 0, nullptr, &pLow)) && pLow) {
        cachePath = pLow;
        CoTaskMemFree(pLow);
    } else {
        wchar_t up[MAX_PATH] = {};
        DWORD n = GetEnvironmentVariableW(L"USERPROFILE", up, MAX_PATH);
        if (n == 0 || n >= MAX_PATH) return false;
        cachePath = up;
        cachePath += L"\\AppData\\LocalLow";
    }
    cachePath += L"\\UFO-Neo\\thumbs\\";
    cachePath += hashHex;
    cachePath += L".bgra";

    HANDLE hFile = CreateFileW(
        cachePath.c_str(), GENERIC_READ,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr
    );
    if (hFile == INVALID_HANDLE_VALUE) return false;

    uint8_t hdr[8] = {};
    DWORD got = 0;
    if (!ReadFile(hFile, hdr, 8, &got, nullptr) || got != 8) {
        CloseHandle(hFile);
        return false;
    }
    uint32_t sw = (uint32_t)hdr[0] | ((uint32_t)hdr[1] << 8) | ((uint32_t)hdr[2] << 16) | ((uint32_t)hdr[3] << 24);
    uint32_t sh = (uint32_t)hdr[4] | ((uint32_t)hdr[5] << 8) | ((uint32_t)hdr[6] << 16) | ((uint32_t)hdr[7] << 24);
    if (sw == 0 || sh == 0 || sw > 512 || sh > 512) {
        CloseHandle(hFile);
        return false;
    }
    const size_t srcLen = (size_t)sw * (size_t)sh * 4;
    if (sw == dim && sh == dim) {
        size_t total = 0;
        while (total < srcLen) {
            DWORD n = 0;
            if (!ReadFile(hFile, outBgra + total, (DWORD)(srcLen - total), &n, nullptr) || n == 0) break;
            total += n;
        }
        CloseHandle(hFile);
        return total == srcLen;
    }

    std::vector<uint8_t> src(srcLen);
    size_t total = 0;
    while (total < srcLen) {
        DWORD n = 0;
        if (!ReadFile(hFile, src.data() + total, (DWORD)(srcLen - total), &n, nullptr) || n == 0) break;
        total += n;
    }
    CloseHandle(hFile);
    if (total != srcLen) return false;

    for (uint32_t dy = 0; dy < dim; dy++) {
        uint32_t sy = (uint32_t)((uint64_t)dy * sh / dim);
        const uint8_t* srow = src.data() + (size_t)sy * (size_t)sw * 4;
        uint8_t* drow = outBgra + (size_t)dy * (size_t)dim * 4;
        for (uint32_t dx = 0; dx < dim; dx++) {
            uint32_t sx = (uint32_t)((uint64_t)dx * sw / dim);
            const uint8_t* sp = srow + (size_t)sx * 4;
            uint8_t* dp = drow + (size_t)dx * 4;
            dp[0] = sp[0];
            dp[1] = sp[1];
            dp[2] = sp[2];
            dp[3] = sp[3];
        }
    }
    return true;
}

static bool ReadBoundedStream(IStream* pstream, std::vector<uint8_t>& out) {
        LARGE_INTEGER zero = {};
        pstream->Seek(zero, STREAM_SEEK_SET, nullptr);
        out.clear();
        out.reserve(64 * 1024);
        uint8_t chunk[65536];
        while (out.size() < MAX_STREAM_BYTES) {
            ULONG want = (ULONG)sizeof(chunk);
            size_t rem = MAX_STREAM_BYTES - out.size();
            if (want > rem) want = (ULONG)rem;
            ULONG got = 0;
            HRESULT hr = pstream->Read(chunk, want, &got);
            if (FAILED(hr)) return false;
            if (got == 0) break;
            out.insert(out.end(), chunk, chunk + got);
        }
        if (out.size() == MAX_STREAM_BYTES) {
            uint8_t probe = 0;
            ULONG got = 0;
            if (SUCCEEDED(pstream->Read(&probe, 1, &got)) && got > 0) {
                out.clear();
                return false;
            }
        }
        return !out.empty();
    }

    static bool ReadBoundedFile(const std::wstring& path, std::vector<uint8_t>& out) {
        HANDLE hFile = CreateFileW(
            path.c_str(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            nullptr,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_SEQUENTIAL_SCAN,
            nullptr
        );
        if (hFile == INVALID_HANDLE_VALUE) return false;
        LARGE_INTEGER fsz = {};
        if (!GetFileSizeEx(hFile, &fsz) || fsz.QuadPart <= 0 || (size_t)fsz.QuadPart > MAX_STREAM_BYTES) {
            CloseHandle(hFile);
            return false;
        }
        out.resize((size_t)fsz.QuadPart);
        size_t total = 0;
        while (total < out.size()) {
            DWORD chunk = (DWORD)((out.size() - total) > 65536 ? 65536 : (out.size() - total));
            DWORD got = 0;
            if (!ReadFile(hFile, out.data() + total, chunk, &got, nullptr)) {
                CloseHandle(hFile);
                out.clear();
                return false;
            }
            if (got == 0) break;
            total += got;
        }
        CloseHandle(hFile);
        out.resize(total);
        return !out.empty();
    }

    LONG m_cRef;
    IStream* m_pStream;
    std::wstring m_filePath;
    std::string m_extUtf8;
};

class UfoClassFactory final : public IClassFactory {
public:
    UfoClassFactory() : m_cRef(1) { InterlockedIncrement(&g_cDllRef); }
    ~UfoClassFactory() { InterlockedDecrement(&g_cDllRef); }

    IFACEMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IClassFactory)) {
            *ppv = static_cast<IClassFactory*>(this);
            AddRef();
            return S_OK;
        }
        return E_NOINTERFACE;
    }
    IFACEMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&m_cRef); }
    IFACEMETHODIMP_(ULONG) Release() override {
        ULONG c = InterlockedDecrement(&m_cRef);
        if (c == 0) delete this;
        return c;
    }

    IFACEMETHODIMP CreateInstance(IUnknown* pUnkOuter, REFIID riid, void** ppv) override {
        if (pUnkOuter) return CLASS_E_NOAGGREGATION;
        UfoThumbProvider* inst = new (std::nothrow) UfoThumbProvider();
        if (!inst) return E_OUTOFMEMORY;
        HRESULT hr = inst->QueryInterface(riid, ppv);
        inst->Release();
        return hr;
    }

    IFACEMETHODIMP LockServer(BOOL fLock) override {
        if (fLock) InterlockedIncrement(&g_cDllRef);
        else InterlockedDecrement(&g_cDllRef);
        return S_OK;
    }

private:
    LONG m_cRef;
};

BOOL APIENTRY DllMain(HINSTANCE hModule, DWORD ul_reason_for_call, LPVOID /*lpReserved*/) {
    if (ul_reason_for_call == DLL_PROCESS_ATTACH) {
        g_hInst = hModule;
        DisableThreadLibraryCalls(hModule);
    }
    return TRUE;
}

extern "C" HRESULT STDAPICALLTYPE DllGetClassObject(
    REFCLSID rclsid, REFIID riid, LPVOID* ppv
) {
    if (!IsEqualCLSID(rclsid, CLSID_UfoNeoThumbProvider)) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    UfoClassFactory* cf = new (std::nothrow) UfoClassFactory();
    if (!cf) return E_OUTOFMEMORY;
    HRESULT hr = cf->QueryInterface(riid, ppv);
    cf->Release();
    return hr;
}

extern "C" HRESULT STDAPICALLTYPE DllCanUnloadNow() {
    return g_cDllRef > 0 ? S_FALSE : S_OK;
}
