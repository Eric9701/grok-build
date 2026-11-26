package tools

import (
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"

	"github.com/go-chi/chi/v5"
)

func newTestRouter(dir string) http.Handler {
	r := chi.NewRouter()
	h := NewHandler(dir)
	r.Get("/tools/{tool}/{version}/{name}", h.ServeHTTP)
	r.Head("/tools/{tool}/{version}/{name}", h.ServeHTTP)
	return r
}

func TestServeBinaryGetAndHead(t *testing.T) {
	dir := t.TempDir()
	targetDir := filepath.Join(dir, "tools", "ocr", "v1.14.3")
	if err := os.MkdirAll(targetDir, 0o755); err != nil {
		t.Fatal(err)
	}
	name := "opencodereview-windows-amd64.exe"
	payload := []byte("fake-ocr-binary")
	if err := os.WriteFile(filepath.Join(targetDir, name), payload, 0o644); err != nil {
		t.Fatal(err)
	}

	r := newTestRouter(dir)

	req := httptest.NewRequest(http.MethodGet, "/tools/ocr/v1.14.3/"+name, nil)
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("get status=%d body=%q", rec.Code, rec.Body.String())
	}
	got, _ := io.ReadAll(rec.Body)
	if string(got) != string(payload) {
		t.Fatalf("payload mismatch: got %q", string(got))
	}
	if ct := rec.Header().Get("Content-Type"); ct != "application/octet-stream" {
		t.Fatalf("content-type=%q", ct)
	}
	if cd := rec.Header().Get("Content-Disposition"); cd == "" {
		t.Fatal("missing content-disposition")
	}
	if cc := rec.Header().Get("Cache-Control"); cc != "public, max-age=86400" {
		t.Fatalf("cache-control=%q", cc)
	}

	head := httptest.NewRequest(http.MethodHead, "/tools/ocr/v1.14.3/"+name, nil)
	hrec := httptest.NewRecorder()
	r.ServeHTTP(hrec, head)
	if hrec.Code != http.StatusOK {
		t.Fatalf("head status=%d", hrec.Code)
	}
}

func TestServeSha256Sum(t *testing.T) {
	dir := t.TempDir()
	targetDir := filepath.Join(dir, "tools", "ocr", "v1.14.3")
	if err := os.MkdirAll(targetDir, 0o755); err != nil {
		t.Fatal(err)
	}
	body := "deadbeef  opencodereview-linux-amd64\n"
	if err := os.WriteFile(filepath.Join(targetDir, "sha256sum.txt"), []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}

	r := newTestRouter(dir)
	req := httptest.NewRequest(http.MethodGet, "/tools/ocr/v1.14.3/sha256sum.txt", nil)
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("status=%d body=%q", rec.Code, rec.Body.String())
	}
	if ct := rec.Header().Get("Content-Type"); ct != "text/plain; charset=utf-8" {
		t.Fatalf("content-type=%q", ct)
	}
	if cc := rec.Header().Get("Cache-Control"); cc != "no-cache" {
		t.Fatalf("cache-control=%q", cc)
	}
	if rec.Header().Get("Content-Disposition") != "" {
		t.Fatalf("sha256sum.txt must not set content-disposition")
	}
	if rec.Body.String() != body {
		t.Fatalf("body=%q", rec.Body.String())
	}
}

func TestMissingFileIs404(t *testing.T) {
	dir := t.TempDir()
	r := newTestRouter(dir)

	req := httptest.NewRequest(http.MethodGet, "/tools/ocr/v9.9.9/sha256sum.txt", nil)
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, req)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("status=%d", rec.Code)
	}
}

func TestMethodNotAllowed(t *testing.T) {
	dir := t.TempDir()
	h := NewHandler(dir)

	req := httptest.NewRequest(http.MethodPost, "/tools/ocr/v1.14.3/sha256sum.txt", nil)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusMethodNotAllowed {
		t.Fatalf("status=%d", rec.Code)
	}
}

func TestRejectPathTraversalAndInvalidSegments(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "secret.txt"), []byte("nope"), 0o644); err != nil {
		t.Fatal(err)
	}

	r := newTestRouter(dir)
	cases := []string{
		"/tools/ocr/v1.14.3/..%2F..%2Fsecret.txt",
		"/tools/..%2Focr/v1.14.3/sha256sum.txt",
		"/tools/ocr/..%2Fv1.14.3/sha256sum.txt",
		"/tools/ocr/v1.14.3/bad%20name",
		"/tools/ocr/v1.14.3/..",
	}
	for _, urlPath := range cases {
		req := httptest.NewRequest(http.MethodGet, urlPath, nil)
		rec := httptest.NewRecorder()
		r.ServeHTTP(rec, req)
		if rec.Code != http.StatusNotFound {
			t.Fatalf("path=%s status=%d body=%q", urlPath, rec.Code, rec.Body.String())
		}
	}
}

func TestValidSegment(t *testing.T) {
	valid := []string{"ocr", "v1.14.3", "opencodereview-windows-amd64.exe", "sha256sum.txt"}
	for _, s := range valid {
		if !ValidSegment(s) {
			t.Fatalf("expected valid: %q", s)
		}
	}
	invalid := []string{"", ".", "..", "a..b", "a/b", `a\b`, "has space", "bad;char"}
	for _, s := range invalid {
		if ValidSegment(s) {
			t.Fatalf("expected invalid: %q", s)
		}
	}
}
