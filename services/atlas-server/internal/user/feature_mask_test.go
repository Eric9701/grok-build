package user

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/atlas-build/atlas-server/internal/auth"
	"github.com/atlas-build/atlas-server/internal/config"
	"github.com/atlas-build/atlas-server/internal/store"
	"github.com/golang-jwt/jwt/v5"
)

type maskUsers struct {
	mask int
	err  error
}

func (m maskUsers) Migrate() error              { return nil }
func (m maskUsers) CreateUser(store.User) error { return nil }
func (m maskUsers) EnsureBootstrapUser(store.User, string) error {
	return nil
}
func (m maskUsers) CreateSession(string, time.Duration) (string, error) {
	return "", store.ErrSessionNotFound
}
func (m maskUsers) GetUserBySession(string) (*store.User, error) {
	return nil, store.ErrSessionNotFound
}
func (m maskUsers) DeleteSession(string) error { return nil }
func (m maskUsers) GetUserByMachineCode(string) (*store.User, error) {
	return nil, store.ErrUserNotFound
}
func (m maskUsers) GetUserByEmail(string) (*store.User, error) {
	return nil, store.ErrUserNotFound
}
func (m maskUsers) GetUserByID(string) (*store.User, error) {
	return nil, store.ErrUserNotFound
}
func (m maskUsers) FeatureMask(string) (int, error) { return m.mask, m.err }

func tokenFor(t *testing.T, secret []byte, userID string) string {
	t.Helper()
	claims := jwt.RegisteredClaims{Subject: userID, ExpiresAt: jwt.NewNumericDate(time.Now().Add(time.Hour))}
	raw, err := jwt.NewWithClaims(jwt.SigningMethodHS256, claims).SignedString(secret)
	if err != nil {
		t.Fatal(err)
	}
	return raw
}

func TestFeatureMaskRequiresBearerAndReturnsGroupMask(t *testing.T) {
	secret := []byte("test-secret")
	authH := auth.NewHandler(config.Config{JWTSecret: secret, AccessTokenTTL: time.Hour}, store.NewMemoryStore(), nil, nil, nil)
	h := NewHandler(config.Config{}, authH, maskUsers{mask: 3}, nil, nil)

	noAuth := httptest.NewRecorder()
	h.FeatureMask(noAuth, httptest.NewRequest(http.MethodGet, "/atlas/v1/feature-mask", nil))
	if noAuth.Code != http.StatusUnauthorized {
		t.Fatalf("status %d", noAuth.Code)
	}

	req := httptest.NewRequest(http.MethodGet, "/atlas/v1/feature-mask", nil)
	req.Header.Set("Authorization", "Bearer "+tokenFor(t, secret, "u1"))
	rec := httptest.NewRecorder()
	h.FeatureMask(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("status %d body %s", rec.Code, rec.Body.String())
	}
	var body struct {
		FeatureMask int `json:"featureMask"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatal(err)
	}
	if body.FeatureMask != 3 {
		t.Fatalf("mask %d", body.FeatureMask)
	}
}

func TestFeatureMaskStoreErrorIsZero(t *testing.T) {
	secret := []byte("test-secret")
	authH := auth.NewHandler(config.Config{JWTSecret: secret}, store.NewMemoryStore(), nil, nil, nil)
	h := NewHandler(config.Config{}, authH, maskUsers{err: store.ErrUserNotFound}, nil, nil)
	req := httptest.NewRequest(http.MethodGet, "/atlas/v1/feature-mask", nil)
	req.Header.Set("Authorization", "Bearer "+tokenFor(t, secret, "u1"))
	rec := httptest.NewRecorder()
	h.FeatureMask(rec, req)
	var body struct {
		FeatureMask int `json:"featureMask"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatal(err)
	}
	if rec.Code != http.StatusOK || body.FeatureMask != 0 {
		t.Fatalf("status %d mask %d", rec.Code, body.FeatureMask)
	}
}
