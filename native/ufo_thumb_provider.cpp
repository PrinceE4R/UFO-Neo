// UFO - Neo Windows Explorer IThumbnailProvider Shell Extension (ufo_neo_thumb.dll)
// Zero third-party dependencies — delegates thumbnail rendering to sibling `ufo-neo.exe --thumbnail-bgra`.
// CLSID: {7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5501}

#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#define WIN32_LEAN_AND_MEAN

#include <windows.h>
#include <shlwapi.h>
#include <shobjidl.h>
#include <thumbcache.h>
#include <propsys.h>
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
#endif

// {7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5501}
static const CLSID CLSID_UfoNeoThumbProvider = {
    0x7f4b2c91, 0x5e8a, 0x4d31, {0x9b, 0x6f, 0x8e, 0x2d, 0x1a, 0x4c, 0x55, 0x01}
};

static HINSTANCE g_hInst = nullptr;
static LONG g_cDllRef = 0;

static std::wstring GetSiblingUfoExePath() {
    wchar_t modPath[MAX_PATH * 2] = {};
    DWORD len = GetModuleFileNameW(g_hInst, modPath, (DWORD)(sizeof(modPath) / sizeof(modPath[0])));
    if (len == 0) return L"";
    std::wstring dir(modPath, len);
    size_t slash = dir.find_last_of(L"\\/");
    if (slash != std::wstring::npos) {
        dir.resize(slash + 1);
    }
    return dir + L"ufo-neo.exe";
}

class UfoThumbProvider final
    : public IInitializeWithFile
    , public IInitializeWithItem
    , public IThumbnailProvider {
public:
    UfoThumbProvider() : m_cRef(1) {
        InterlockedIncrement(&g_cDllRef);
    }

    ~UfoThumbProvider() {
        InterlockedDecrement(&g_cDllRef);
    }

    // IUnknown
    IFACEMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = nullptr;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IThumbnailProvider)) {
            *ppv = static_cast<IThumbnailProvider*>(this);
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

    // IInitializeWithFile
    IFACEMETHODIMP Initialize(LPCWSTR pszFilePath, DWORD /*grfMode*/) override {
        if (!pszFilePath || !pszFilePath[0]) return E_INVALIDARG;
        m_filePath = pszFilePath;
        return S_OK;
    }

    // IInitializeWithItem (required by Windows 10/11 Explorer)
    IFACEMETHODIMP Initialize(IShellItem* psi, DWORD /*grfMode*/) override {
        if (!psi) return E_INVALIDARG;
        PWSTR pszPath = nullptr;
        HRESULT hr = psi->GetDisplayName(SIGDN_FILESYSPATH, &pszPath);
        if (FAILED(hr) || !pszPath) return E_FAIL;
        m_filePath = pszPath;
        CoTaskMemFree(pszPath);
        return S_OK;
    }

    // IThumbnailProvider
    IFACEMETHODIMP GetThumbnail(UINT cx, HBITMAP* phbmp, WTS_ALPHATYPE* pdwAlpha) override {
        if (!phbmp || !pdwAlpha) return E_POINTER;
        *phbmp = nullptr;
        *pdwAlpha = WTSAT_UNKNOWN;
        if (m_filePath.empty()) return E_UNEXPECTED;

        std::wstring exePath = GetSiblingUfoExePath();
        if (exePath.empty() || GetFileAttributesW(exePath.c_str()) == INVALID_FILE_ATTRIBUTES) {
            return E_FAIL;
        }

        // Create unique temp path for raw BGRA thumbnail transfer
        wchar_t tempDir[MAX_PATH] = {};
        if (!GetTempPathW(MAX_PATH, tempDir)) return E_FAIL;
        wchar_t tempFile[MAX_PATH] = {};
        if (!GetTempFileNameW(tempDir, L"ufo", 0, tempFile)) return E_FAIL;

        UINT dim = cx;
        if (dim < 64) dim = 64;
        if (dim > 512) dim = 512;

        std::wstring cmdLine = L"\"" + exePath + L"\" --thumbnail-bgra \"" + m_filePath +
                               L"\" \"" + tempFile + L"\" " + std::to_wstring(dim);
        std::vector<wchar_t> cmdBuf(cmdLine.begin(), cmdLine.end());
        cmdBuf.push_back(L'\0');

        STARTUPINFOW si = {};
        si.cb = sizeof(si);
        si.dwFlags = STARTF_USESHOWWINDOW;
        si.wShowWindow = SW_HIDE;
        PROCESS_INFORMATION pi = {};

        BOOL ok = CreateProcessW(
            exePath.c_str(),
            cmdBuf.data(),
            nullptr,
            nullptr,
            FALSE,
            CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS,
            nullptr,
            nullptr,
            &si,
            &pi
        );
        if (!ok) {
            DeleteFileW(tempFile);
            return E_FAIL;
        }

        DWORD waitRes = WaitForSingleObject(pi.hProcess, 6000);
        if (waitRes == WAIT_TIMEOUT) {
            TerminateProcess(pi.hProcess, 1);
        }
        DWORD exitCode = 1;
        GetExitCodeProcess(pi.hProcess, &exitCode);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);

        if (waitRes != WAIT_OBJECT_0 || exitCode != 0) {
            DeleteFileW(tempFile);
            return E_FAIL;
        }

        // Read [u32 w, u32 h, BGRA...] buffer
        HANDLE hFile = CreateFileW(tempFile, GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
        if (hFile == INVALID_HANDLE_VALUE) {
            DeleteFileW(tempFile);
            return E_FAIL;
        }

        LARGE_INTEGER fileSize = {};
        if (!GetFileSizeEx(hFile, &fileSize) || fileSize.QuadPart < 8 || fileSize.QuadPart > 8 * 1024 * 1024) {
            CloseHandle(hFile);
            DeleteFileW(tempFile);
            return E_FAIL;
        }

        std::vector<uint8_t> raw((size_t)fileSize.QuadPart);
        DWORD bytesRead = 0;
        BOOL readOk = ReadFile(hFile, raw.data(), (DWORD)raw.size(), &bytesRead, nullptr);
        CloseHandle(hFile);
        DeleteFileW(tempFile);

        if (!readOk || bytesRead < 8) return E_FAIL;

        uint32_t w = 0, h = 0;
        memcpy(&w, raw.data(), 4);
        memcpy(&h, raw.data() + 4, 4);
        size_t expected = 8 + (size_t)w * (size_t)h * 4;
        if (w == 0 || h == 0 || w > 1024 || h > 1024 || raw.size() < expected) {
            return E_FAIL;
        }

        BITMAPINFO bmi = {};
        bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
        bmi.bmiHeader.biWidth = (LONG)w;
        bmi.bmiHeader.biHeight = -(LONG)h; // Top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        void* pBits = nullptr;
        HBITMAP hbmp = CreateDIBSection(nullptr, &bmi, DIB_RGB_COLORS, &pBits, nullptr, 0);
        if (!hbmp || !pBits) {
            if (hbmp) DeleteObject(hbmp);
            return E_OUTOFMEMORY;
        }

        memcpy(pBits, raw.data() + 8, (size_t)w * (size_t)h * 4);
        *phbmp = hbmp;
        *pdwAlpha = WTSAT_ARGB;
        return S_OK;
    }

private:
    LONG m_cRef;
    std::wstring m_filePath;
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
