#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <objidl.h>
#include <ole2.h>
#include <shlobj.h>

#include <algorithm>
#include <array>
#include <cstring>
#include <iostream>
#include <stdexcept>
#include <string_view>
#include <vector>

using Bytes = std::vector<unsigned char>;
constexpr CLIPFORMAT kDescriptor = 0xc001;
constexpr CLIPFORMAT kContents = 0xc002;

struct Record {
    FORMATETC format;
    Bytes bytes;
};

static void require(bool condition, const char* message) {
    if (!condition) throw std::runtime_error(message);
}

static void check(HRESULT hr, const char* operation) {
    if (FAILED(hr)) throw std::runtime_error(operation);
}

static FORMATETC format(CLIPFORMAT id, LONG index, DWORD media) {
    return {id, nullptr, DVASPECT_CONTENT, index, media};
}

static Bytes bytes(std::string_view value) {
    return {value.begin(), value.end()};
}

template<class T>
static Bytes representation(const T& value) {
    const auto* p = reinterpret_cast<const unsigned char*>(&value);
    return Bytes(p, p + sizeof(T));
}

static bool same_format(const FORMATETC& offered, const FORMATETC& requested) {
    return offered.cfFormat == requested.cfFormat &&
        !offered.ptd && !requested.ptd &&
        offered.dwAspect == requested.dwAspect &&
        offered.lindex == requested.lindex;
}

struct Medium {
    STGMEDIUM value{};
    ~Medium() { if (value.tymed != TYMED_NULL) ReleaseStgMedium(&value); }
    Medium() = default;
    Medium(const Medium&) = delete;
    Medium& operator=(const Medium&) = delete;
};

class MemoryObject final : public IDataObject {
public:
    explicit MemoryObject(std::vector<Record> records, bool* destroyed = nullptr)
        : records_(std::move(records)), destroyed_(destroyed) {}

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (iid != IID_IUnknown && iid != IID_IDataObject) return E_NOINTERFACE;
        *out = static_cast<IDataObject*>(this);
        AddRef();
        return S_OK;
    }

    ULONG STDMETHODCALLTYPE AddRef() override { return ++refs_; }

    ULONG STDMETHODCALLTYPE Release() override {
        const auto remaining = --refs_;
        if (!remaining) delete this;
        return remaining;
    }

    HRESULT STDMETHODCALLTYPE QueryGetData(FORMATETC* requested) override {
        if (!requested) return E_POINTER;
        return find(*requested) ? S_OK : DV_E_FORMATETC;
    }

    HRESULT STDMETHODCALLTYPE GetData(FORMATETC* requested, STGMEDIUM* out) override {
        if (!requested || !out) return E_POINTER;
        *out = {};
        const auto* record = find(*requested);
        if (!record) return DV_E_FORMATETC;
        const auto size = record->bytes.size();
        if (record->format.tymed == TYMED_HGLOBAL) {
            auto mem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size);
            if (!mem) return E_OUTOFMEMORY;
            void* target = GlobalLock(mem);
            if (!target) { GlobalFree(mem); return E_OUTOFMEMORY; }
            std::memcpy(target, record->bytes.data(), size);
            GlobalUnlock(mem);
            out->tymed = TYMED_HGLOBAL;
            out->hGlobal = mem;
            return S_OK;
        }
        if (record->format.tymed != TYMED_ISTREAM) return DV_E_TYMED;
        IStream* stream = nullptr;
        HRESULT hr = CreateStreamOnHGlobal(nullptr, TRUE, &stream);
        if (FAILED(hr)) return hr;
        ULONG written = 0;
        hr = stream->Write(record->bytes.data(), static_cast<ULONG>(size), &written);
        if (FAILED(hr) || written != size) {
            stream->Release();
            return FAILED(hr) ? hr : E_FAIL;
        }
        out->tymed = TYMED_ISTREAM;
        out->pstm = stream;
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE EnumFormatEtc(DWORD direction, IEnumFORMATETC** out) override {
        if (direction != DATADIR_GET) return E_NOTIMPL;
        if (!out) return E_POINTER;
        try {
            std::vector<FORMATETC> offers;
            for (const auto& record : records_) {
                auto f = record.format;
                if (f.cfFormat == kContents) f.lindex = -1;
                auto same = std::find_if(offers.begin(), offers.end(),
                    [&f](const FORMATETC& old) { return same_format(old, f); });
                if (same == offers.end()) offers.push_back(f);
                else same->tymed |= f.tymed;
            }
            return SHCreateStdEnumFmtEtc(static_cast<UINT>(offers.size()), offers.data(), out);
        } catch (const std::bad_alloc&) {
            return E_OUTOFMEMORY;
        }
    }

    HRESULT STDMETHODCALLTYPE GetDataHere(FORMATETC*, STGMEDIUM*) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE GetCanonicalFormatEtc(FORMATETC*, FORMATETC* out) override {
        if (out) out->ptd = nullptr;
        return E_NOTIMPL;
    }
    HRESULT STDMETHODCALLTYPE SetData(FORMATETC*, STGMEDIUM*, BOOL) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE DAdvise(FORMATETC*, DWORD, IAdviseSink*, DWORD*) override { return OLE_E_ADVISENOTSUPPORTED; }
    HRESULT STDMETHODCALLTYPE DUnadvise(DWORD) override { return OLE_E_ADVISENOTSUPPORTED; }
    HRESULT STDMETHODCALLTYPE EnumDAdvise(IEnumSTATDATA**) override { return OLE_E_ADVISENOTSUPPORTED; }

private:
    ~MemoryObject() { if (destroyed_) *destroyed_ = true; }
    const Record* find(const FORMATETC& requested) const {
        const auto it = std::find_if(records_.begin(), records_.end(),
            [&requested](const Record& r) {
                return same_format(r.format, requested) && (r.format.tymed & requested.tymed);
            });
        return it == records_.end() ? nullptr : &*it;
    }
    ULONG refs_ = 1;
    std::vector<Record> records_;
    bool* destroyed_;
};

template<class T>
struct Com {
    T* value = nullptr;
    ~Com() { reset(); }
    Com() = default;
    Com(const Com&) = delete;
    Com& operator=(const Com&) = delete;
    void reset() { if (value) { value->Release(); value = nullptr; } }
};

static constexpr std::size_t kProbeLimit = 1024 * 1024;

static Bytes read(IDataObject& object, FORMATETC wanted) {
    Medium medium;
    check(object.GetData(&wanted, &medium.value), "IDataObject::GetData did not supply requested format and index");
    require(medium.value.tymed == wanted.tymed, "wrong returned medium");
    if (wanted.tymed == TYMED_HGLOBAL) {
        const auto size = GlobalSize(medium.value.hGlobal);
        require(size && size <= kProbeLimit, "unexpected HGLOBAL size");
        Bytes result(size);
        const auto* data = GlobalLock(medium.value.hGlobal);
        require(data, "GlobalLock failed");
        std::memcpy(result.data(), data, size);
        GlobalUnlock(medium.value.hGlobal);
        return result;
    }
    require(wanted.tymed == TYMED_ISTREAM && medium.value.pstm, "missing stream");
    auto& stream = *medium.value.pstm;
    check(stream.Seek({}, STREAM_SEEK_SET, nullptr), "IStream::Seek failed");
    Bytes result;
    std::array<unsigned char, 256> block;
    while (true) {
        ULONG count = 0;
        const auto hr = stream.Read(block.data(), static_cast<ULONG>(block.size()), &count);
        check(hr, "IStream::Read failed");
        require(count <= block.size() && result.size() + count <= kProbeLimit, "stream exceeds test budget");
        result.insert(result.end(), block.begin(), block.begin() + count);
        if (hr == S_FALSE || !count) break;
    }
    return result;
}

static bool same_payload(const Bytes& actual, const Record& expected) {
    const auto& data = expected.bytes;
    if (expected.format.tymed != TYMED_HGLOBAL) return actual == data;
    if (actual.size() < data.size() || !std::equal(data.begin(), data.end(), actual.begin())) {
        return false;
    }
    return std::all_of(actual.begin() + data.size(), actual.end(),
        [](unsigned char byte) { return byte == 0; });
}

static std::vector<FORMATETC> enumerate(IDataObject& object) {
    Com<IEnumFORMATETC> enumerator;
    check(object.EnumFormatEtc(DATADIR_GET, &enumerator.value), "enum formats failed");
    std::vector<FORMATETC> items;
    for (;;) {
        FORMATETC next{};
        ULONG count = 0;
        const auto hr = enumerator.value->Next(1, &next, &count);
        if (next.ptd) {
            CoTaskMemFree(next.ptd);
            throw std::runtime_error("probe does not implement target-device formats");
        }
        if (hr == S_FALSE) break;
        check(hr, "IEnumFORMATETC::Next failed");
        require(count == 1 && items.size() < 32, "invalid format enumeration");
        items.push_back(next);
    }
    return items;
}

static LONG file_count(IDataObject& source) {
    const auto group = read(source, format(kDescriptor, -1, TYMED_HGLOBAL));
    UINT count = 0;
    require(group.size() >= sizeof(count), "missing descriptor count");
    std::memcpy(&count, group.data(), sizeof(count));
    require(count > 0 && count <= 32 &&
            group.size() >= sizeof(count) + count * sizeof(FILEDESCRIPTORW),
        "invalid descriptor count");
    return static_cast<LONG>(count);
}

static std::vector<Record> capture(IDataObject& source, bool flat) {
    std::vector<Record> snapshot;
    for (const auto& offer : enumerate(source)) {
        constexpr auto supported = TYMED_HGLOBAL | TYMED_ISTREAM;
        require(offer.tymed && !(offer.tymed & ~supported), "unsupported medium");
        const bool indexed = offer.cfFormat == kContents;
        require(!indexed || offer.lindex == -1, "expected one Shell file-offer entry");
        const LONG first = indexed ? 0 : offer.lindex;
        const LONG count = indexed ? file_count(source) : 1;
        for (LONG offset = 0; offset < count; ++offset) {
            bool have_data = false;
            for (auto medium : {TYMED_HGLOBAL, TYMED_ISTREAM}) {
                if (!(offer.tymed & medium)) continue;
                auto selected = offer;
                selected.lindex = first + offset;
                selected.tymed = medium;
                const auto advertised = source.QueryGetData(&selected);
                if (indexed && (advertised == DV_E_FORMATETC || advertised == DV_E_TYMED)) continue;
                require(advertised == S_OK, "unexpected result when requesting a medium");
                Record record{selected, read(source, selected)};
                auto previous = flat ? std::find_if(snapshot.begin(), snapshot.end(),
                    [&selected](const Record& r) { return r.format.cfFormat == selected.cfFormat; })
                    : snapshot.end();
                if (previous == snapshot.end()) snapshot.push_back(std::move(record));
                else *previous = std::move(record);
                have_data = true;
            }
            require(have_data, "file index has no supported medium");
        }
    }
    return snapshot;
}

static std::vector<Record> fixture() {
    struct TwoDescriptors {
        UINT count;
        FILEDESCRIPTORW entries[2];
    } desc{};
    desc.count = 2;
    desc.entries[0].dwFlags = FD_FILESIZE;
    desc.entries[1].dwFlags = FD_FILESIZE;
    const wchar_t first_name[] = L"first-dummy.txt";
    const wchar_t second_name[] = L"second-dummy.txt";
    std::copy_n(first_name, std::size(first_name), desc.entries[0].cFileName);
    std::copy_n(second_name, std::size(second_name), desc.entries[1].cFileName);
    auto first = bytes("first-file-payload");
    auto second = bytes("second-file-payload");
    desc.entries[0].nFileSizeLow = static_cast<DWORD>(first.size());
    desc.entries[1].nFileSizeLow = static_cast<DWORD>(second.size());
    const DROPFILES drops{sizeof(DROPFILES), {}, FALSE, TRUE};
    auto paths = representation(drops);
    const wchar_t names[] = L"C:\\omni-probe\\first-dummy.txt\0C:\\omni-probe\\second-dummy.txt\0";
    const auto names_bytes = representation(names);
    paths.insert(paths.end(), names_bytes.begin(), names_bytes.end());
    const wchar_t text[] = L"plain text control";
    return {
        {format(kDescriptor, -1, TYMED_HGLOBAL), representation(desc)},
        {format(kContents, 0, TYMED_ISTREAM), first},
        {format(kContents, 0, TYMED_HGLOBAL), std::move(first)},
        {format(kContents, 1, TYMED_ISTREAM), std::move(second)},
        {format(CF_HDROP, -1, TYMED_HGLOBAL), std::move(paths)},
        {format(CF_UNICODETEXT, -1, TYMED_HGLOBAL), representation(text)},
    };
}

int main(int argc, char** argv) {
    const bool flat = argc == 2 && std::string_view(argv[1]) == "--flat";
    if (argc > 1 && !flat) return 2;
    const auto init = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    if (FAILED(init)) return 2;
    int status = 0;
    try {
        bool source_destroyed = false;
        const auto expected = fixture();
        Com<IDataObject> source, restored;
        source.value = new MemoryObject(expected, &source_destroyed);
        const auto expected_offers = enumerate(*source.value);
        const auto file_offer = std::find_if(expected_offers.begin(), expected_offers.end(),
            [](const FORMATETC& offer) { return offer.cfFormat == kContents; });
        require(file_offer != expected_offers.end() && file_offer->lindex == -1 &&
                std::count_if(expected_offers.begin(), expected_offers.end(),
                    [](const FORMATETC& offer) { return offer.cfFormat == kContents; }) == 1,
            "source must enumerate exactly one FileContents offer");
        auto snapshot = capture(*source.value, flat);
        source.reset();
        require(source_destroyed, "source survived snapshot capture");
        restored.value = new MemoryObject(std::move(snapshot));

        for (const auto& entry : expected) {
            if (entry.format.cfFormat != kContents) {
                require(same_payload(read(*restored.value, entry.format), entry),
                    "descriptor / CF_HDROP / Unicode text changed");
            }
        }
        std::cout << "PASS: original source destroyed; descriptor, CF_HDROP, and Unicode text intact\n";

        const auto actual_offers = enumerate(*restored.value);
        if (flat) {
            const auto lost = std::find_if(expected.begin(), expected.end(), [](const Record& entry) {
                return entry.format.cfFormat == kContents && entry.format.lindex == 0 &&
                    entry.format.tymed == TYMED_ISTREAM;
            });
            const auto kept = std::find_if(expected.begin(), expected.end(), [](const Record& entry) {
                return entry.format.cfFormat == kContents && entry.format.lindex == 1 &&
                    entry.format.tymed == TYMED_ISTREAM;
            });
            require(lost != expected.end() && kept != expected.end(), "missing expected test records");
            auto lost_request = lost->format;
            Medium missing;
            require(restored.value->GetData(&lost_request, &missing.value) == DV_E_FORMATETC,
                "RED must demonstrate the actual index 0 GetData failure");
            require(same_payload(read(*restored.value, kept->format), *kept),
                "RED must preserve all surviving index 1 bytes");
            std::cerr << "RED: format-ID-only snapshot lost FileContents lindex=0; lindex=1 bytes intact\n";
            status = 1;
        } else {
            for (const auto& entry : expected) {
                if (entry.format.cfFormat == kContents) {
                    require(same_payload(read(*restored.value, entry.format), entry),
                        "FileContents format, lindex, medium, or bytes changed");
                }
            }
            auto unavailable = format(kContents, 1, TYMED_HGLOBAL);
            Medium missing;
            require(restored.value->GetData(&unavailable, &missing.value) == DV_E_FORMATETC,
                "index 1 incorrectly acquired an HGLOBAL alternative");
            require(actual_offers.size() == expected_offers.size(), "format count changed");
            for (std::size_t i = 0; i < expected_offers.size(); ++i) {
                require(same_format(actual_offers[i], expected_offers[i]) &&
                    actual_offers[i].tymed == expected_offers[i].tymed,
                    "format order or offered media changed");
            }
            std::cout << "GREEN (in-memory probe only): lindex 0 and 1, both media, and enumeration preserved\n";
        }
    } catch (const std::exception& error) {
        std::cerr << "probe error: " << error.what() << '\n';
        status = 2;
    }
    CoUninitialize();
    return status;
}
