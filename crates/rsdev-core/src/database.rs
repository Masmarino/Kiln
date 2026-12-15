//! Lire une base : SQLite par la commande `sqlite3` du système, PostgreSQL par [`crate::postgres`].
//! Elle ne s'écrit que par [`Source::execute`], que l'interface n'appelle qu'en mode écriture.

use std::{
    io::Read as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{mongo, mssql, mysql, oracle, postgres::Url};

/// Au-delà, les lignes suivantes ne sont pas montrées.
pub const MAX_ROWS: usize = 500;
const MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Grid {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Le résultat a été coupé.
    pub truncated: bool,
}

/// Une table et la requête qui montre son contenu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub select: String,
    /// Le nom complet, entre guillemets, tel qu'on l'écrit dans une requête.
    pub ident: String,
    /// Le serveur lit `\` comme un échappement dans une chaîne (MySQL) : il faut alors le doubler.
    pub escape_backslash: bool,
    /// Le serveur veut `N'…'` pour les chaînes Unicode (SQL Server).
    pub national: bool,
}

/// Ce que l'explorateur sait lire.
#[derive(Debug, Clone)]
pub enum Source {
    Sqlite(PathBuf),
    Postgres(Url),
    Mysql(mysql::Url),
    Mssql(mssql::Url),
    Mongo(mongo::Url),
    Oracle(oracle::Url),
}

impl Source {
    pub fn name(&self) -> String {
        match self {
            Source::Sqlite(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            Source::Postgres(url) => url.label(),
            Source::Mysql(url) => url.label(),
            Source::Mssql(url) => url.label(),
            Source::Mongo(url) => url.label(),
            Source::Oracle(url) => url.label(),
        }
    }

    /// Une adresse `postgres://`, `mysql://`, `mariadb://` ou `sqlserver://`.
    pub fn parse(text: &str) -> Option<Self> {
        Url::parse(text)
            .map(Source::Postgres)
            .or_else(|| mysql::Url::parse(text).map(Source::Mysql))
            .or_else(|| mssql::Url::parse(text).map(Source::Mssql))
            .or_else(|| mongo::Url::parse(text).map(Source::Mongo))
            .or_else(|| oracle::Url::parse(text).map(Source::Oracle))
    }

    /// Une base de documents (MongoDB) : on n'y écrit pas du SQL, et ses lectures ne commencent pas par `select`.
    pub fn is_document_store(&self) -> bool {
        matches!(self, Source::Mongo(_))
    }

    pub fn tables(&self) -> Result<Vec<Table>, String> {
        match self {
            Source::Sqlite(path) => Ok(tables(path)?
                .into_iter()
                .map(|name| Table {
                    select: select_all(&name),
                    ident: quote(&name),
                    escape_backslash: false,
                    national: false,
                    name,
                })
                .collect()),
            Source::Postgres(url) => url.tables(),
            Source::Mysql(url) => url.tables(),
            Source::Mssql(url) => url.tables(),
            Source::Mongo(url) => url.tables(),
            Source::Oracle(url) => url.tables(),
        }
    }

    pub fn query(&self, sql: &str) -> Result<Grid, String> {
        match self {
            Source::Sqlite(path) => query(path, sql),
            Source::Postgres(url) => url.query(sql),
            Source::Mysql(url) => url.query(sql),
            Source::Mssql(url) => url.query(sql),
            Source::Mongo(url) => url.query(sql),
            Source::Oracle(url) => url.query(sql),
        }
    }

    /// Les colonnes de la clé primaire d'une table, dans l'ordre : sans elle, une ligne ne s'adresse pas.
    pub fn primary_key(&self, table: &Table) -> Result<Vec<String>, String> {
        let sql = match self {
            Source::Mysql(url) => return url.primary_key(table),
            Source::Mssql(url) => return url.primary_key(table),
            Source::Mongo(url) => return url.primary_key(table),
            Source::Oracle(url) => return url.primary_key(table),
            Source::Sqlite(_) => format!(
                "SELECT name FROM pragma_table_info('{}') WHERE pk > 0 ORDER BY pk",
                table.name.replace('\'', "''")
            ),
            Source::Postgres(_) => format!(
                "SELECT a.attname FROM pg_index i JOIN pg_attribute a ON a.attrelid = i.indrelid \
                 AND a.attnum = ANY(i.indkey) WHERE i.indrelid = '{}'::regclass AND i.indisprimary \
                 ORDER BY array_position(i.indkey::int2[], a.attnum)",
                table.ident.replace('\'', "''")
            ),
        };
        Ok(self
            .query(&sql)?
            .rows
            .into_iter()
            .filter_map(|row| row.into_iter().next())
            .collect())
    }

    /// Écrit : exécute les instructions d'un seul bloc (tout ou rien) et dit ce qui a changé.
    pub fn execute(&self, sql: &str) -> Result<String, String> {
        if let Source::Mongo(url) = self {
            return url.execute(sql);
        }
        check_write(sql)?;
        match self {
            Source::Sqlite(path) => execute(path, sql),
            Source::Postgres(url) => url.execute(sql),
            Source::Mysql(url) => url.execute(sql),
            Source::Mssql(url) => url.execute(sql),
            Source::Mongo(url) => url.execute(sql),
            Source::Oracle(url) => url.execute(sql),
        }
    }
}

pub fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn literal(value: &str, table: &Table) -> String {
    if value == "NULL" {
        return "NULL".into();
    }
    let value = match table.escape_backslash {
        true => value.replace('\\', "\\\\"),
        false => value.to_owned(),
    };
    let prefix = if table.national { "N" } else { "" };
    format!("{prefix}'{}'", value.replace('\'', "''"))
}

/// La condition qui désigne une ligne par sa clé primaire.
fn row_condition(
    columns: &[String],
    row: &[String],
    keys: &[String],
    table: &Table,
) -> Result<String, String> {
    if keys.is_empty() {
        return Err("Cette table n'a pas de clé primaire : modifiez-la en SQL".into());
    }
    let mut conditions = Vec::new();
    for key in keys {
        let at = columns
            .iter()
            .position(|c| c == key)
            .ok_or_else(|| format!("La colonne « {key} » de la clé n'est pas affichée"))?;
        conditions.push(format!("{} = {}", quote(key), literal(&row[at], table)));
    }
    Ok(conditions.join(" AND "))
}

/// Le `DELETE` d'une ligne repérée par sa clé primaire.
pub fn delete_row(
    table: &Table,
    columns: &[String],
    row: &[String],
    keys: &[String],
) -> Result<String, String> {
    Ok(format!(
        "DELETE FROM {} WHERE {}",
        table.ident,
        row_condition(columns, row, keys, table)?
    ))
}

/// L'`INSERT` d'une ligne : une colonne laissée vide (`None`) prend sa valeur par défaut.
pub fn insert_row(table: &Table, columns: &[String], values: &[Option<String>]) -> String {
    let given: Vec<(&String, &String)> = columns
        .iter()
        .zip(values)
        .filter_map(|(c, v)| v.as_ref().map(|v| (c, v)))
        .collect();
    if given.is_empty() {
        return format!("INSERT INTO {} DEFAULT VALUES", table.ident);
    }
    format!(
        "INSERT INTO {} ({}) VALUES ({})",
        table.ident,
        given
            .iter()
            .map(|(c, _)| quote(c))
            .collect::<Vec<_>>()
            .join(", "),
        given
            .iter()
            .map(|(_, v)| literal(v, table))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// L'`UPDATE` qui change une cellule d'une ligne repérée par sa clé primaire.
/// Les valeurs sont celles de la grille : « NULL » désigne l'absence de valeur.
pub fn update_cell(
    table: &Table,
    columns: &[String],
    row: &[String],
    keys: &[String],
    column: usize,
    value: &str,
) -> Result<String, String> {
    let name = columns.get(column).ok_or("colonne inconnue")?;
    let condition = row_condition(columns, row, keys, table)?;
    Ok(format!(
        "UPDATE {} SET {} = {} WHERE {}",
        table.ident,
        quote(name),
        literal(value, table),
        condition
    ))
}

const FILES: [&str; 4] = [
    ".env",
    ".env.local",
    ".env.development",
    ".env.development.local",
];

/// Une adresse de serveur trouvée dans les fichiers d'environnement du projet.
#[derive(Debug, Clone)]
pub struct Found {
    pub name: String,
    pub file: &'static str,
    pub source: Source,
}

/// Les adresses `postgres://`, `mysql://`, `mariadb://` et `sqlserver://` des fichiers `.env` du projet.
pub fn found_in(root: &Path) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for file in FILES {
        let Ok(text) = std::fs::read_to_string(root.join(file)) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches(['"', '\'']);
            let Some(source) = Source::parse(value).filter(|_| !name.starts_with('#')) else {
                continue;
            };
            if !found.iter().any(|f| f.source.name() == source.name()) {
                found.push(Found {
                    name: name.trim().to_owned(),
                    file,
                    source,
                });
            }
        }
    }
    found
}

/// Le premier mot de l'instruction, en minuscules, sans parenthèse.
pub fn first_word(sql: &str) -> String {
    sql.trim_start_matches(|c: char| c == '(' || c.is_whitespace())
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// L'instruction ne fait que lire.
pub fn is_read(sql: &str) -> bool {
    matches!(
        first_word(sql).as_str(),
        "select" | "with" | "values" | "table" | "show" | "explain" | "pragma"
    )
}

/// Ce qu'on refuse d'écrire sans confirmation : effacer ou modifier toute une table d'un coup.
pub fn check_write(sql: &str) -> Result<(), String> {
    for statement in split(sql) {
        let lower = statement.to_ascii_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
            .collect();
        let first = words.first().copied().unwrap_or("");
        if matches!(first, "update" | "delete") && !words.contains(&"where") {
            return Err(format!(
                "{} sans WHERE touche toutes les lignes : ajoutez WHERE true si c'est voulu",
                first.to_uppercase()
            ));
        }
    }
    Ok(())
}

/// Les instructions d'un texte, séparées par des points-virgules hors des chaînes.
pub(crate) fn split(sql: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in sql.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == ';' => {
                statements.push(std::mem::take(&mut current));
                continue;
            }
            None => {}
        }
        current.push(c);
    }
    statements.push(current);
    statements.retain(|s| !s.trim().is_empty());
    statements
}

/// SQLite : toutes les instructions dans une transaction, puis le nombre de lignes touchées.
fn execute(database: &Path, sql: &str) -> Result<String, String> {
    let sql = sql.trim();
    if sql.starts_with('.') {
        return Err("Seul le SQL est accepté".into());
    }
    let script = format!("BEGIN;\n{sql}\n;\nSELECT total_changes();\nCOMMIT;");
    let output = Command::new("sqlite3")
        .args(["-batch", "-safe", "-bail", "-ascii", "-noheader"])
        .arg(database)
        .arg(script)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("sqlite3 : {e}"))?;
    if !output.status.success() {
        // En cas d'erreur, la transaction n'est pas validée : rien n'a changé.
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let changes = text
        .split(['\u{1e}', '\u{1f}', '\n'])
        .find(|s| !s.trim().is_empty())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    Ok(describe_changes(changes))
}

pub fn describe_changes(changes: u64) -> String {
    match changes {
        0 => "Exécuté, aucune ligne modifiée".into(),
        1 => "Exécuté, 1 ligne modifiée".into(),
        n => format!("Exécuté, {n} lignes modifiées"),
    }
}

/// L'extension d'un fichier de base SQLite.
pub fn is_database(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e == "db" || e == "sqlite" || e == "sqlite3")
}

pub fn query(database: &Path, sql: &str) -> Result<Grid, String> {
    let sql = sql.trim();
    // Une commande « .shell » ou « .open » ne passe pas par SQL.
    if sql.starts_with('.') {
        return Err("Seul le SQL est accepté".into());
    }
    let mut child = Command::new("sqlite3")
        .args(["-batch", "-safe", "-readonly", "-ascii", "-header"])
        .args(["-nullvalue", "NULL"])
        .arg(database)
        .arg(sql)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("sqlite3 : {e}"))?;
    let mut output = Vec::new();
    let mut errors = String::new();
    if let Some(stdout) = child.stdout.take() {
        stdout
            .take(MAX_BYTES)
            .read_to_end(&mut output)
            .map_err(|e| e.to_string())?;
    }
    let cut = output.len() as u64 == MAX_BYTES;
    if cut {
        // Ne pas attendre un résultat sans fin.
        child.kill().ok();
    } else if let Some(mut stderr) = child.stderr.take() {
        stderr.read_to_string(&mut errors).ok();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() && !cut {
        return Err(errors.trim().to_owned());
    }
    Ok(parse(&String::from_utf8_lossy(&output), cut))
}

/// Le mode `-ascii` sépare les champs par U+001F et les lignes par U+001E.
fn parse(output: &str, cut: bool) -> Grid {
    let mut lines = output
        .split_terminator('\u{1e}')
        .map(|line| line.split('\u{1f}').map(str::to_owned).collect());
    let columns = lines.next().unwrap_or_default();
    let rows: Vec<Vec<String>> = lines.by_ref().take(MAX_ROWS).collect();
    let truncated = cut || lines.next().is_some();
    Grid {
        columns,
        rows,
        truncated,
    }
}

/// Les tables et les vues de la base.
pub fn tables(database: &Path) -> Result<Vec<String>, String> {
    let sql = "SELECT name FROM sqlite_master WHERE type IN ('table','view') \
               AND name NOT LIKE 'sqlite_%' ORDER BY name";
    Ok(query(database, sql)?
        .rows
        .into_iter()
        .filter_map(|row| row.into_iter().next())
        .collect())
}

/// La requête qui montre le contenu d'une table.
pub fn select_all(table: &str) -> String {
    format!(
        "SELECT * FROM \"{}\" LIMIT {}",
        table.replace('"', "\"\""),
        MAX_ROWS + 1
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("essai.db");
        let sql = "CREATE TABLE \"a b\"(id INTEGER, nom TEXT); \
                   INSERT INTO \"a b\" VALUES (1, 'un,\ndeux'), (2, NULL);";
        let status = Command::new("sqlite3")
            .arg(&path)
            .arg(sql)
            .status()
            .unwrap();
        assert!(status.success());
        (dir, path)
    }

    #[test]
    fn tables_are_listed_and_read() {
        let (_dir, path) = database();
        assert_eq!(tables(&path).unwrap(), ["a b"]);
        let grid = query(&path, &select_all("a b")).unwrap();
        assert_eq!(grid.columns, ["id", "nom"]);
        assert_eq!(grid.rows, [["1", "un,\ndeux"], ["2", "NULL"]]);
        assert!(!grid.truncated);
    }

    #[test]
    fn writing_is_atomic_and_counted() {
        let (_dir, path) = database();
        let source = Source::Sqlite(path.clone());
        let done = source
            .execute("INSERT INTO \"a b\" VALUES (3, 'trois'); UPDATE \"a b\" SET nom = 'x' WHERE id = 1")
            .unwrap();
        assert_eq!(done, "Exécuté, 2 lignes modifiées");
        // Une erreur au milieu annule tout.
        assert!(
            source
                .execute(
                    "INSERT INTO \"a b\" VALUES (4, 'quatre'); INSERT INTO inconnue VALUES (1)"
                )
                .is_err()
        );
        let rows = query(&path, &select_all("a b")).unwrap().rows;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ["1", "x"]);
    }

    #[test]
    fn a_cell_is_updated_through_its_key() {
        let (_dir, path) = database();
        let source = Source::Sqlite(path);
        let table = source.tables().unwrap().remove(0);
        // Sans clé primaire, la ligne ne s'adresse pas.
        assert!(source.primary_key(&table).unwrap().is_empty());
        source
            .execute("CREATE TABLE cle(a INT, b INT, t TEXT, PRIMARY KEY (b, a)); INSERT INTO cle VALUES (1, 2, 'x'), (1, 3, 'y')")
            .unwrap();
        let table = source
            .tables()
            .unwrap()
            .into_iter()
            .find(|t| t.name == "cle")
            .unwrap();
        let keys = source.primary_key(&table).unwrap();
        assert_eq!(keys, ["b", "a"]);
        let grid = source.query(&table.select).unwrap();
        let sql = update_cell(&table, &grid.columns, &grid.rows[1], &keys, 2, "l'été").unwrap();
        assert_eq!(
            sql,
            "UPDATE \"cle\" SET \"t\" = 'l''été' WHERE \"b\" = '3' AND \"a\" = '1'"
        );
        source.execute(&sql).unwrap();
        let rows = source.query(&table.select).unwrap().rows;
        assert_eq!(rows, [["1", "2", "x"], ["1", "3", "l'été"]]);
        let sql = update_cell(&table, &grid.columns, &grid.rows[0], &keys, 2, "NULL").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&table.select).unwrap().rows[0][2], "NULL");
    }

    #[test]
    fn rows_are_inserted_and_deleted() {
        let (_dir, path) = database();
        let source = Source::Sqlite(path);
        source
            .execute("CREATE TABLE p(id INTEGER PRIMARY KEY, nom TEXT NOT NULL DEFAULT 'sans nom', age INT)")
            .unwrap();
        let table = source
            .tables()
            .unwrap()
            .into_iter()
            .find(|t| t.name == "p")
            .unwrap();
        let columns: Vec<String> = ["id", "nom", "age"].map(String::from).to_vec();
        let sql = insert_row(&table, &columns, &[None, None, None]);
        assert_eq!(sql, "INSERT INTO \"p\" DEFAULT VALUES");
        source.execute(&sql).unwrap();
        let sql = insert_row(
            &table,
            &columns,
            &[None, Some("l'une".into()), Some("NULL".into())],
        );
        assert_eq!(
            sql,
            "INSERT INTO \"p\" (\"nom\", \"age\") VALUES ('l''une', NULL)"
        );
        source.execute(&sql).unwrap();
        let grid = source.query(&table.select).unwrap();
        assert_eq!(
            grid.rows,
            [["1", "sans nom", "NULL"], ["2", "l'une", "NULL"]]
        );
        let keys = source.primary_key(&table).unwrap();
        let sql = delete_row(&table, &grid.columns, &grid.rows[0], &keys).unwrap();
        assert_eq!(sql, "DELETE FROM \"p\" WHERE \"id\" = '1'");
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&table.select).unwrap().rows.len(), 1);
        assert!(delete_row(&table, &grid.columns, &grid.rows[0], &[]).is_err());
    }

    /// Contre un vrai serveur, seulement si `RSDEV_TEST_POSTGRES` en donne l'adresse : la base doit contenir
    /// les tables `personnes(id serial, nom, age)` et `cle(a, b, t)` à clé composée (b, a).
    #[test]
    fn postgres_writes_when_a_server_is_given() {
        let Ok(address) = std::env::var("RSDEV_TEST_POSTGRES") else {
            return;
        };
        let source = Source::Postgres(Url::parse(&address).expect("adresse"));
        let tables = source.tables().unwrap();
        let find = |name: &str| tables.iter().find(|t| t.name == name).unwrap().clone();
        let people = find("personnes");
        assert_eq!(source.primary_key(&people).unwrap(), ["id"]);
        assert_eq!(source.primary_key(&find("cle")).unwrap(), ["b", "a"]);
        // Une erreur au milieu annule tout.
        assert!(
            source
                .execute(
                    "INSERT INTO personnes(nom) VALUES ('fantome'); INSERT INTO inconnue VALUES (1)"
                )
                .is_err()
        );
        let before = source.query(&people.select).unwrap().rows.len();
        // Ajouter, modifier une cellule, supprimer.
        let columns = source.query(&people.select).unwrap().columns;
        let sql = insert_row(
            &people,
            &columns,
            &[None, Some("Grace".into()), Some("85".into())],
        );
        assert_eq!(source.execute(&sql).unwrap(), "Exécuté, 1 ligne modifiée");
        let grid = source.query(&people.select).unwrap();
        assert_eq!(grid.rows.len(), before + 1);
        let keys = source.primary_key(&people).unwrap();
        let last = grid.rows.last().unwrap();
        assert_eq!(last[1], "Grace");
        let sql = update_cell(&people, &grid.columns, last, &keys, 2, "86").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(
            source.query(&people.select).unwrap().rows.last().unwrap()[2],
            "86"
        );
        let sql = update_cell(&people, &grid.columns, last, &keys, 2, "NULL").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(
            source.query(&people.select).unwrap().rows.last().unwrap()[2],
            "NULL"
        );
        let sql = delete_row(&people, &grid.columns, last, &keys).unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&people.select).unwrap().rows.len(), before);
        // Une table à clé composée.
        let cle = find("cle");
        let grid = source.query(&cle.select).unwrap();
        let keys = source.primary_key(&cle).unwrap();
        let sql = update_cell(&cle, &grid.columns, &grid.rows[0], &keys, 2, "l'été").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&cle.select).unwrap().rows[0][2], "l'été");
    }

    /// Contre un vrai serveur, seulement si `RSDEV_TEST_MYSQL` en donne l'adresse : la base doit contenir
    /// `personnes(id auto_increment, nom, age)` et `cle(a, b, t)` à clé composée (b, a).
    #[test]
    fn mssql_reads_and_writes_when_a_server_is_given() {
        let Ok(address) = std::env::var("RSDEV_TEST_MSSQL") else {
            return;
        };
        let source = Source::parse(&address).expect("adresse");
        assert!(matches!(source, Source::Mssql(_)));
        let tables = source.tables().unwrap();
        let find = |name: &str| tables.iter().find(|t| t.name == name).unwrap().clone();
        let people = find("personnes");
        assert_eq!(source.primary_key(&people).unwrap(), ["id"]);
        assert_eq!(source.primary_key(&find("cle")).unwrap(), ["b", "a"]);
        // Lecture seule : une écriture par `query` est refusée, et rien n'est gardé.
        assert!(source.query("DELETE FROM personnes WHERE id = 1").is_err());
        assert!(source.query("SELECT 1; DROP TABLE personnes").is_err());
        let before = source.query(&people.select).unwrap().rows.len();
        assert!(
            source
                .query("WITH c AS (SELECT * FROM personnes) DELETE FROM c")
                .is_err()
                || source.query(&people.select).unwrap().rows.len() == before,
            "une écriture déguisée en WITH ne doit rien garder"
        );
        assert_eq!(
            source.query("SELECT 'a;b' AS x;").unwrap().rows[0][0],
            "a;b"
        );
        // Une erreur au milieu annule tout.
        assert!(
            source
                .execute("INSERT INTO personnes(nom) VALUES (N'fantome'); INSERT INTO inconnue VALUES (1)")
                .is_err()
        );
        assert_eq!(source.query(&people.select).unwrap().rows.len(), before);
        let columns = source.query(&people.select).unwrap().columns;
        assert_eq!(columns, ["id", "nom", "age"]);
        let sql = insert_row(
            &people,
            &columns,
            &[None, Some("Gr\\ace l'été œ".into()), Some("85".into())],
        );
        assert_eq!(source.execute(&sql).unwrap(), "Exécuté, 1 ligne modifiée");
        let grid = source.query(&people.select).unwrap();
        let keys = source.primary_key(&people).unwrap();
        let last = grid.rows.last().unwrap();
        assert_eq!(last[1], "Gr\\ace l'été œ", "Unicode et antislash survivent");
        let sql = update_cell(&people, &grid.columns, last, &keys, 2, "NULL").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(
            source.query(&people.select).unwrap().rows.last().unwrap()[2],
            "NULL"
        );
        let sql = delete_row(&people, &grid.columns, last, &keys).unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&people.select).unwrap().rows.len(), before);
        let cle = find("cle");
        let grid = source.query(&cle.select).unwrap();
        let keys = source.primary_key(&cle).unwrap();
        let sql = update_cell(&cle, &grid.columns, &grid.rows[0], &keys, 2, "l'été").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&cle.select).unwrap().rows[0][2], "l'été");
    }

    #[test]
    fn mysql_reads_and_writes_when_a_server_is_given() {
        let Ok(address) = std::env::var("RSDEV_TEST_MYSQL") else {
            return;
        };
        let source = Source::parse(&address).expect("adresse");
        assert!(matches!(source, Source::Mysql(_)));
        let tables = source.tables().unwrap();
        let find = |name: &str| tables.iter().find(|t| t.name == name).unwrap().clone();
        let people = find("personnes");
        assert_eq!(source.primary_key(&people).unwrap(), ["id"]);
        assert_eq!(source.primary_key(&find("cle")).unwrap(), ["b", "a"]);
        // Lecture seule : une écriture par `query` est refusée.
        assert!(source.query("DELETE FROM personnes WHERE id = 1").is_err());
        assert!(source.query("SELECT 1; DROP TABLE personnes").is_err());
        assert!(
            source
                .query("SELECT 1; COMMIT; DROP TABLE personnes")
                .is_err()
        );
        assert_eq!(
            source.query("SELECT 'a;b' AS x;").unwrap().rows[0][0],
            "a;b"
        );
        // Une erreur au milieu annule tout (la table `personnes` n'a pas de DDL ici).
        let before = source.query(&people.select).unwrap().rows.len();
        assert!(
            source
                .execute(
                    "INSERT INTO personnes(nom) VALUES ('fantome'); INSERT INTO inconnue VALUES (1)"
                )
                .is_err()
        );
        assert_eq!(source.query(&people.select).unwrap().rows.len(), before);
        let columns = source.query(&people.select).unwrap().columns;
        let sql = insert_row(
            &people,
            &columns,
            &[None, Some("Gr\\ace l'été".into()), Some("85".into())],
        );
        assert_eq!(source.execute(&sql).unwrap(), "Exécuté, 1 ligne modifiée");
        let grid = source.query(&people.select).unwrap();
        let keys = source.primary_key(&people).unwrap();
        let last = grid.rows.last().unwrap();
        assert_eq!(last[1], "Gr\\ace l'été", "l'antislash survit à l'écriture");
        let sql = update_cell(&people, &grid.columns, last, &keys, 2, "NULL").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(
            source.query(&people.select).unwrap().rows.last().unwrap()[2],
            "NULL"
        );
        let sql = delete_row(&people, &grid.columns, last, &keys).unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&people.select).unwrap().rows.len(), before);
        let cle = find("cle");
        let grid = source.query(&cle.select).unwrap();
        let keys = source.primary_key(&cle).unwrap();
        let sql = update_cell(&cle, &grid.columns, &grid.rows[0], &keys, 2, "l'été").unwrap();
        source.execute(&sql).unwrap();
        assert_eq!(source.query(&cle.select).unwrap().rows[0][2], "l'été");
    }

    #[test]
    fn mass_changes_need_a_where() {
        assert!(check_write("DELETE FROM t").is_err());
        assert!(check_write("update t set a = 1; select 1").is_err());
        assert!(check_write("DELETE FROM t WHERE id = 1").is_ok());
        assert!(check_write("DELETE FROM t WHERE true").is_ok());
        assert!(check_write("INSERT INTO t VALUES (';delete')").is_ok());
        assert!(is_read(" (SELECT 1)") && is_read("pragma x") && !is_read("drop table t"));
    }

    #[test]
    fn nothing_can_be_written_or_run() {
        let (_dir, path) = database();
        assert!(query(&path, "DELETE FROM \"a b\"").is_err());
        assert!(query(&path, " .shell echo").is_err());
        assert!(query(&path, "SELECT 1;\n.shell echo").is_err());
        assert_eq!(query(&path, &select_all("a b")).unwrap().rows.len(), 2);
    }

    #[test]
    fn addresses_come_from_env_files_without_showing_passwords() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".env"),
            "# DATABASE_URL=postgres://x@y/z\nAUTRE=1\n\
             export DATABASE_URL=\"postgresql://bob:secret@db.example:6000/shop?schema=public\"\n\
             MYSQL_URL='mysql://root:hunter2@127.0.0.1:3307/app'\n",
        )
        .unwrap();
        let found = found_in(dir.path());
        let names: Vec<String> = found.iter().map(|f| f.source.name()).collect();
        assert_eq!(
            names,
            ["bob@db.example:6000/shop", "root@127.0.0.1:3307/app"]
        );
        let shown = format!("{found:?}");
        assert!(!shown.contains("secret") && !shown.contains("hunter2"));
    }
}
