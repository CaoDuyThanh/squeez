FIXTURE                               BEFORE    AFTER  REDUCTION  LATENCY STATUS
──────────────────────────────────────────────────────────────────────────────
bundle_install.txt                      121tk     121tk         0%       2ms  ✅
cargo_test_fail.txt                     308tk     233tk        25%       2ms  ✅
cargo_test_multi.txt                    395tk     286tk        28%       2ms  ✅
cargo_test_ok.txt                       204tk     140tk        32%       2ms  ✅
cargo_test_real_multicrate.raw.txt      531tk     403tk        25%       2ms  ✅
cat_claude_md.txt                     18407tk   18407tk         0%       3ms  ✅
docker_logs.txt                         665tk     665tk         0%       2ms  ✅
env_dump.txt                            441tk     441tk         0%       2ms  ✅
find_deep.txt                           424tk     424tk         0%       2ms  ✅
git_copilot_session.txt                 640tk     640tk         0%       2ms  ✅
git_diff.txt                            502tk     499tk         1%       2ms  ✅
git_diff_large.txt                   193380tk  193290tk         1%      23ms  ✅
git_log_200.txt                        2692tk    2692tk         0%       2ms  ✅
git_status.txt                           50tk      50tk         0%       2ms  ✅
grep_rg.txt                            1752tk    1752tk         0%       2ms  ✅
intensity_budget80.txt                 4418tk    4418tk         0%       2ms  ✅
ls_la.txt                              1782tk    1712tk         4%       2ms  ✅
mdcompress_claude_md.txt                316tk     270tk        15%       2ms  ✅
mdcompress_en_prose.txt                 514tk     445tk        14%       2ms  ✅
mdcompress_prose.txt                    187tk     141tk        25%       2ms  ✅
mdcompress_ptbr_prose.txt               558tk     479tk        15%       2ms  ✅
mypy_errors.txt                         650tk     650tk         0%       2ms  ✅
npm_install.txt                         524tk     245tk        54%       2ms  ✅
pip_install.txt                         406tk     406tk         0%       2ms  ✅
ps_aux.txt                            40373tk   37496tk         8%       7ms  ✅
rsync_transfer.txt                      912tk     912tk         0%       2ms  ✅
shellcheck_findings.txt                 335tk     335tk         0%       2ms  ✅
summarize_huge.txt                    82257tk   82257tk         0%      10ms  ✅
systemctl_status.txt                    732tk     732tk         0%       2ms  ✅
xcodebuild_build.txt                   1881tk    1881tk         0%       2ms  ✅

PASS: 30/30  FAIL: 0/30
