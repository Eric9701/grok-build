// Package tools serves versioned third-party CLI tool binaries (such as ocr)
// hosted under releasesDir/tools/{tool}/{version}/{name}.
package tools

import (
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strings"

	"github.com/go-chi/chi/v5"
)

var safeSegmentRe = regexp.MustCompile(`^[A-Za-z0-9._-]+$`)

// Handler serves GET/HEAD /tools/{tool}/{version}/{name} from Dir/tools/{tool}/{version}/{name}.
type Handler struct {
	Dir string // releasesDir root
}

// NewHandler returns a tools static artifact handler rooted at releasesDir.
func NewHandler(releasesDir string) *Handler {
	return &Handler{Dir: releasesDir}
}

// ValidSegment reports whether s is a safe single path segment.
func ValidSegment(s string) bool {
	if s == "" || s == "." || s == ".." || strings.Contains(s, "..") {
		return false
	}
	return safeSegmentRe.MatchString(s)
}

// ServeHTTP handles GET/HEAD /tools/{tool}/{version}/{name}.
func (h *Handler) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
		return
	}
	if h.Dir == "" {
		http.Error(w, "releases directory not configured", http.StatusServiceUnavailable)
		return
	}

	tool := chi.URLParam(r, "tool")
	version := chi.URLParam(r, "version")
	name := chi.URLParam(r, "name")
	if !ValidSegment(tool) || !ValidSegment(version) || !ValidSegment(name) {
		http.NotFound(w, r)
		return
	}

	baseDir := filepath.Join(h.Dir, "tools")
	full := filepath.Join(baseDir, tool, version, name)

	absBase, err := filepath.Abs(baseDir)
	if err != nil {
		http.Error(w, "tools dir error", http.StatusInternalServerError)
		return
	}
	absFile, err := filepath.Abs(full)
	if err != nil {
		http.NotFound(w, r)
		return
	}
	rel, err := filepath.Rel(absBase, absFile)
	if err != nil || rel == "." || rel == ".." || strings.HasPrefix(rel, ".."+string(os.PathSeparator)) {
		http.NotFound(w, r)
		return
	}

	fi, err := os.Stat(absFile)
	if err != nil || fi.IsDir() {
		http.NotFound(w, r)
		return
	}

	lower := strings.ToLower(name)
	switch {
	case lower == "sha256sum.txt" || strings.HasSuffix(lower, ".txt"):
		w.Header().Set("Cache-Control", "no-cache")
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	default:
		w.Header().Set("Cache-Control", "public, max-age=86400")
		w.Header().Set("Content-Type", "application/octet-stream")
		w.Header().Set("Content-Disposition", `attachment; filename="`+name+`"`)
	}

	http.ServeFile(w, r, absFile)
}
