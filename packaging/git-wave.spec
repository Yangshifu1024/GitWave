%global debug_package %{nil}
%global _build_id_links none

Name: git-wave
Version: %{gitwave_version}
Release: 1
Summary: GitWave desktop workbench
License: MIT
URL: https://github.com/Yangshifu1024/GitWave
Requires: ca-certificates, fontconfig, git, vulkan-loader

%description
Native desktop workbench for Git repository workspaces and change review.

%install
mkdir -p "%{buildroot}"
cp -a "$GITWAVE_RPM_PAYLOAD/." "%{buildroot}/"

%files
/usr/bin/gitwave
%dir /usr/lib/gitwave
/usr/lib/gitwave/gitwave-gpui
/usr/share/applications/GitWave.desktop
/usr/share/icons/hicolor/128x128/apps/gitwave.png
%dir /usr/share/doc/git-wave
%license /usr/share/doc/git-wave/copyright
