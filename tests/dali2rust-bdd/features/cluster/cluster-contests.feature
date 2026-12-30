@stage-I6
Feature: Cluster — two nodes command one channel at once

  Two nodes that command one channel in the same moment send past each other,
  so each hears the other's command after it ran its own. Every command
  carries its place in one order: one more than the greatest its sender had
  heard, and of two equal ones the higher node's is the later. A node that
  hears an older command after a newer one leaves it undone when the newer
  states all it would, and otherwise runs the newer again after it, so every
  wire ends at the same command. What a hand on this node gave after the
  neighbour's command had run here is not run again. The order decides only
  within a quarter of a second: a node that heard nothing is obeyed once the
  contest is over. The scenarios play the neighbours on the cluster hub in frames of the production
  codec.

  Background:
    Given the controller runs on a cluster hub as board "02:00:00:0a:0b:01" at "10.0.0.1"
    When I PATCH JSON {"cluster_name":"hall","node_number":0,"enabled":true} to "/api/v1/cluster"
    And I PUT JSON {"record":{"number":16,"birth_mark":{"generation":1,"nonce":5}},"send":true,"accept":true} to "/api/v1/cluster/channel-parts/0/7"
    And a board "02:00:00:0a:0b:02" at "10.0.0.2" pulses as node 1 of cluster "hall" for installation "site-b"
    And a board "02:00:00:0a:0b:03" at "10.0.0.3" pulses as node 2 of cluster "hall" for installation "site-c"
    Then the JSON pointer "/nodes/1/heard" at "/api/v1/cluster/status" should eventually be "true"
    And the JSON pointer "/own/state" at "/api/v1/cluster/status" should eventually be "running"
    Given a DALI mock transport with no response

  @id:CLU-440
  Scenario Outline: Of two commands given at once the older is left undone when it comes second
    When the board "<first>" sends the command <of_first> and at once the board "<second>" the command <of_second>, each twice
    Then the JSON pointer "/cluster/commands_received_total" at "/api/v1/stats" should eventually be "4"
    And the JSON pointer "/cluster_commands_crossed/overtaken_total" at "/api/v1/stats/causes" should eventually be "1"
    And the JSON pointer "/cluster_commands_crossed/run_again_total" at "/api/v1/stats/causes" should eventually be "0"
    And the DALI mock transport forward trace should eventually be exactly "<trace>"

    Examples:
      | first             | of_first                                    | second            | of_second                                   | trace |
      | 02:00:00:0a:0b:02 | {"channel":[16,1,5],"level":200,"order":5} | 02:00:00:0a:0b:03 | {"channel":[16,1,5],"level":100,"order":4} | 8EC8  |
      | 02:00:00:0a:0b:03 | {"channel":[16,1,5],"level":100,"order":5} | 02:00:00:0a:0b:02 | {"channel":[16,1,5],"level":200,"order":5} | 8E64  |

  @id:CLU-444
  Scenario Outline: The later command runs whenever it comes after the older one
    When the board "<first>" sends the command <of_first> twice with one sequence number
    Then the DALI mock transport forward trace should eventually be exactly "<before>"
    When the board "<second>" sends the command <of_second> twice with one sequence number
    Then the DALI mock transport forward trace should eventually be exactly "<trace>"
    And the JSON pointer "/cluster_commands_crossed/overtaken_total" at "/api/v1/stats/causes" should eventually be "0"

    Examples:
      | first             | of_first                                    | before | second            | of_second                                   | trace      |
      | 02:00:00:0a:0b:03 | {"channel":[16,1,5],"level":100,"order":4} | 8E64   | 02:00:00:0a:0b:02 | {"channel":[16,1,5],"level":200,"order":5} | 8E64, 8EC8 |
      | 02:00:00:0a:0b:02 | {"channel":[16,1,5],"level":200,"order":5} | 8EC8   | 02:00:00:0a:0b:03 | {"channel":[16,1,5],"level":100,"order":5} | 8EC8, 8E64 |

  @id:CLU-441
  Scenario: A newer command that does not state all the older one would is run again after it
    When the board "02:00:00:0a:0b:02" sends the command {"channel":[16,1,5],"recall":"max_level","order":5} and at once the board "02:00:00:0a:0b:03" the command {"channel":[16,1,5],"level":100,"order":4}, each twice
    Then the DALI mock transport forward trace should eventually be exactly "8F05, 8E64, 8F05"
    And the JSON pointer "/cluster_commands_crossed/run_again_total" at "/api/v1/stats/causes" should eventually be "1"
    And the JSON pointer "/cluster_commands_crossed/overtaken_total" at "/api/v1/stats/causes" should eventually be "0"

  @id:CLU-446
  Scenario: A step is run again after an older level that undid it
    When the board "02:00:00:0a:0b:02" sends the command {"channel":[16,1,5],"dim":"step_up","order":5} and at once the board "02:00:00:0a:0b:03" the command {"channel":[16,1,5],"level":100,"order":4}, each twice
    Then the DALI mock transport forward trace should eventually be exactly "8F03, 8E64, 8F03"
    And the JSON pointer "/cluster_commands_crossed/run_again_total" at "/api/v1/stats/causes" should eventually be "1"

  @id:CLU-442
  Scenario: A node that heard none of the others is obeyed once the contest is over
    When the board "02:00:00:0a:0b:02" sends the command {"channel":[16,1,5],"level":200,"order":500} twice with one sequence number
    Then the DALI mock transport forward trace should eventually be exactly "8EC8"
    And the cluster hub should carry no command from this controller within 500 ms
    When the board "02:00:00:0a:0b:03" sends the command {"channel":[16,1,5],"level":100,"order":1} twice with one sequence number
    Then the DALI mock transport forward trace should eventually be exactly "8EC8, 8E64"
    And the JSON pointer "/cluster_commands_crossed/overtaken_total" at "/api/v1/stats/causes" should eventually be "0"

  @id:CLU-443
  Scenario: A command given here takes its place after everything this node heard
    When the board "02:00:00:0a:0b:02" sends info page 0 of set 3 as the last page with [{"channel":16,"mark":[1,5],"name":"Hall"}]
    Then the JSON pointer "/name" at "/api/v1/cluster/channels/16" should eventually be "Hall"
    When the board "02:00:00:0a:0b:02" sends the command {"channel":[16,1,5],"level":200,"order":500} twice with one sequence number
    Then the DALI mock transport forward trace should eventually be exactly "8EC8"
    When the cluster hub sets aside what this controller has sent so far
    And I PUT JSON {"power":"on","level":100} to "/api/v1/cluster/channels/16/target-state"
    Then the response status should be 200
    And the cluster hub should carry from this controller the command {"channel":[16,1,5],"level":100,"executed_on_wire":0,"order":501} twice with one sequence number
    And the DALI mock transport forward trace should eventually be exactly "8EC8, 8E64"

  @id:CLU-445
  Scenario: A command given here after a neighbour's has run is not run again over the next one
    When the board "02:00:00:0a:0b:02" sends the command {"channel":[16,1,5],"level":200,"order":5} twice with one sequence number
    Then the DALI mock transport forward trace should eventually be exactly "8EC8"
    When the cluster hub sets aside what this controller has sent so far
    And I PUT JSON {"power":"on","level":50} to "/api/v1/adapters/0/groups/7/target-state"
    Then the DALI mock transport forward trace should eventually be exactly "8EC8, 8E32"
    When I PUT JSON {"power":"on","level":80} to "/api/v1/adapters/0/groups/7/target-state"
    Then the cluster hub should carry from this controller the commands [{"channel":[16,1,5],"level":50,"executed_on_wire":0,"order":6},{"channel":[16,1,5],"level":80,"executed_on_wire":0,"order":7}] in this order, each twice with one sequence number
    And the DALI mock transport forward trace should eventually be exactly "8EC8, 8E32, 8E50"
    And the JSON pointer "/cluster_commands_crossed/run_again_total" at "/api/v1/stats/causes" should eventually be "0"
