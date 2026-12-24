//! MCP servers there are to install: the user's own registries, GitHub's and the official one, all in the official
//! format. An entry is anyone's JSON, so a part of it that cannot be read is left out and the rest still shows.

mod parse;
mod read;

pub use read::Popular;

pub use drift_types::mcp::directory::{
    Argument, ArgumentKind, Directory, DirectoryServer, Input, Named, Package, PackageTransport, Remote, RemoteKind,
    Searched, one_line,
};

/// The best matches first, and the most starred where they match alike.
pub fn rank(servers: &mut [DirectoryServer], query: &str) {
    servers.sort_by_cached_key(|server| std::cmp::Reverse((server.score(query), server.stars)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(name: &str, title: &str, description: &str, stars: u64) -> DirectoryServer {
        DirectoryServer {
            name: name.into(),
            title: title.into(),
            description: description.into(),
            publisher: name.split('/').next().unwrap().rsplit('.').next().unwrap().into(),
            stars,
            ..DirectoryServer::default()
        }
    }

    #[test]
    fn title_then_name_then_the_rest_decides_and_stars_break_ties() {
        let mut servers = vec![
            server("io.github.netdata/mcp-server", "Netdata", "Monitoring", 80_000),
            server(
                "io.github.github/github-mcp-server",
                "GitHub",
                "Repos and issues",
                30_000,
            ),
            server("com.acme/browse", "Browser Kit", "Drives a browser", 10),
            DirectoryServer {
                topics: vec!["browser".into()],
                ..server("com.other/tools", "Toolbox", "Includes a browser", 5_000)
            },
        ];
        let found = |servers: &mut Vec<DirectoryServer>, query: &str| -> Vec<String> {
            rank(servers, query);
            let matching = servers
                .iter()
                .filter(|server| query.is_empty() || server.score(query) > 0);
            matching.map(|server| server.title.clone()).collect()
        };
        assert_eq!(found(&mut servers, ""), ["Netdata", "GitHub", "Toolbox", "Browser Kit"]);
        assert_eq!(found(&mut servers, "github"), ["GitHub"]);
        assert_eq!(found(&mut servers, "browser"), ["Browser Kit", "Toolbox"]);
        assert_eq!(found(&mut servers, "Browser kit"), ["Browser Kit"]);
    }

    #[test]
    fn a_server_installs_under_its_title_or_the_end_of_its_name() {
        assert_eq!(
            server("io.github.github/github-mcp-server", "GitHub", "", 0).install_name(),
            "github"
        );
        assert_eq!(server("io.example/docs.v2", "", "", 0).install_name(), "docs-v2");
        let long = "A title that is far too long to be a name";
        assert_eq!(server("io.example/docs", long, "", 0).install_name(), "docs");
    }
}
