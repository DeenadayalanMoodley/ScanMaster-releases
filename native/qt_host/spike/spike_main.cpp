// Week-1 spike gate 1: prove the shim's QTextEdit renders and accepts
// input while pumped from a plain Win32 GetMessage loop.
//
// Success = the editor appears, text can be typed, and the process
// exits cleanly with WM_CLOSE.
#include "scanmaster_qt_host.h"

#include <windows.h>

static smqh_editor_t* g_editor = nullptr;

static LRESULT CALLBACK WndProc(HWND hwnd, UINT msg, WPARAM w, LPARAM l)
{
    switch (msg) {
    case WM_SIZE:
        if (g_editor) {
            smqh_editor_set_geometry(g_editor, 0, 0, LOWORD(l), HIWORD(l));
        }
        return 0;
    case WM_SETFOCUS:
    case WM_ACTIVATE:
        if (g_editor && (msg == WM_SETFOCUS || LOWORD(w) != WA_INACTIVE)) {
            smqh_editor_focus(g_editor);
        }
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, w, l);
}

int WINAPI wWinMain(HINSTANCE hInstance, HINSTANCE, PWSTR, int nCmdShow)
{
    smqh_init();

    WNDCLASSW wc{};
    wc.lpfnWndProc = WndProc;
    wc.hInstance = hInstance;
    wc.lpszClassName = L"SmqhSpikeHost";
    wc.hCursor = LoadCursor(nullptr, IDC_ARROW);
    wc.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_WINDOW + 1);
    RegisterClassW(&wc);

    HWND host = CreateWindowExW(
        0, L"SmqhSpikeHost", L"ScanMaster Qt shim spike",
        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        CW_USEDEFAULT, CW_USEDEFAULT, 900, 600,
        nullptr, nullptr, hInstance, nullptr);

    RECT rc{};
    GetClientRect(host, &rc);
    g_editor = smqh_editor_create(host, 0, 0, rc.right, rc.bottom);
    if (!g_editor) return 1;

    smqh_editor_set_plain_text(g_editor,
        L"Spike ok. Type here to prove Qt events flow.\r\n");
    // (native/qt_host/spike_main.cpp only sets plain text via the C
    // ABI. Heading-level test content lives in the Rust spike.)

    // Idle-pump Qt via a WM_TIMER. 10 ms is plenty for keystrokes.
    SetTimer(host, 1, 10, nullptr);
    smqh_editor_focus(g_editor);

    MSG m;
    while (GetMessageW(&m, nullptr, 0, 0)) {
        if (m.message == WM_TIMER && m.hwnd == host && m.wParam == 1) {
            smqh_pump_events();
            continue;
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }

    smqh_editor_destroy(g_editor);
    g_editor = nullptr;
    return static_cast<int>(m.wParam);
}
