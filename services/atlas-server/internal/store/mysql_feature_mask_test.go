package store

import (
	"database/sql"
	"errors"
	"regexp"
	"testing"

	sqlmock "github.com/DATA-DOG/go-sqlmock"
	"github.com/go-sql-driver/mysql"
)

const featureMaskQuery = `SELECT CASE
        WHEN u.feature_group_id IS NULL OR u.feature_group_id = '' THEN COALESCE(d.feature_mask, 0)
        WHEN g.enabled = 1 THEN COALESCE(g.feature_mask, 0)
        ELSE 0
      END
 FROM users u
 LEFT JOIN feature_groups g ON g.group_id = u.feature_group_id
 LEFT JOIN feature_groups d ON d.is_default = 1 AND d.enabled = 1
 WHERE u.user_id = ?`

func TestMySQLFeatureMaskQuery(t *testing.T) {
	cases := []struct {
		name string
		mask int
	}{
		{"未分配用户回退到启用的默认组", 5},
		{"默认组停用或无默认组按0兜底", 0},
		{"显式分配启用组返回本组控制码", 8},
		{"显式分配组停用或缺失按0兜底", 0},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			db, mock, err := sqlmock.New()
			if err != nil {
				t.Fatal(err)
			}
			defer db.Close()
			mock.ExpectQuery(regexp.QuoteMeta(featureMaskQuery)).
				WithArgs("u1").
				WillReturnRows(sqlmock.NewRows([]string{"featureMask"}).AddRow(tc.mask))
			st := &MySQLStore{db: db}
			got, err := st.FeatureMask("u1")
			if err != nil || got != tc.mask {
				t.Fatalf("FeatureMask = %d, %v; want %d", got, err, tc.mask)
			}
			if err := mock.ExpectationsWereMet(); err != nil {
				t.Fatal(err)
			}
		})
	}
}

func TestMySQLFeatureMaskFallbacks(t *testing.T) {
	t.Run("用户不存在返回0", func(t *testing.T) {
		db, mock, err := sqlmock.New()
		if err != nil {
			t.Fatal(err)
		}
		defer db.Close()
		mock.ExpectQuery(regexp.QuoteMeta(featureMaskQuery)).
			WithArgs("missing").
			WillReturnError(sql.ErrNoRows)
		got, err := (&MySQLStore{db: db}).FeatureMask("missing")
		if err != nil || got != 0 {
			t.Fatalf("FeatureMask = %d, %v; want 0, nil", got, err)
		}
		if err := mock.ExpectationsWereMet(); err != nil {
			t.Fatal(err)
		}
	})

	t.Run("旧库缺列按最小权限0兜底", func(t *testing.T) {
		db, mock, err := sqlmock.New()
		if err != nil {
			t.Fatal(err)
		}
		defer db.Close()
		mock.ExpectQuery(regexp.QuoteMeta(featureMaskQuery)).
			WithArgs("u1").
			WillReturnError(&mysql.MySQLError{Number: 1054, Message: "Unknown column 'd.is_default' in 'on clause'"})
		got, err := (&MySQLStore{db: db}).FeatureMask("u1")
		if err != nil || got != 0 {
			t.Fatalf("FeatureMask = %d, %v; want 0, nil", got, err)
		}
		if err := mock.ExpectationsWereMet(); err != nil {
			t.Fatal(err)
		}
	})

	t.Run("其他数据库错误向上返回", func(t *testing.T) {
		db, mock, err := sqlmock.New()
		if err != nil {
			t.Fatal(err)
		}
		defer db.Close()
		mock.ExpectQuery(regexp.QuoteMeta(featureMaskQuery)).
			WithArgs("u1").
			WillReturnError(errors.New("connection lost"))
		if _, err := (&MySQLStore{db: db}).FeatureMask("u1"); err == nil {
			t.Fatal("期望返回数据库错误")
		}
	})
}
