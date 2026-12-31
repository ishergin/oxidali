@stage-R20
Feature: Master switches — a list that goes out and comes on in its order

  A press puts the rows out from the top to the bottom with the pauses of the
  list, and the next one lights them from the bottom to the top. A room changes
  the whole of it at once, without the pauses of its own. Lamp 1 answers at short
  address 0 and lamp 2 at 1, so 0064 is lamp 1 lit at 100 and 0200 is lamp 2 put
  out.

  Background:
    Given in-memory slice persistence is enabled for the host stack
    And lamps 1 to 5 and a panel are on the line
    And room 1 "Hall" is lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
    And room 2 "Bath" is lit by
      | light  | usual | night |
      | lamp 2 | 80    | 3     |
    And room 3 "Kitchen" is lit by
      | light  | usual | night |
      | lamp 3 | 60    | -     |

  @id:MASTER-020
  Scenario: A press puts the rooms out from the top, and the next one lights them from the bottom
    Given another master has set lamps 1, 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
      | room 3 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200, 0400" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "043C" and nothing more
    When 30 s pass
    Then the lamps should be told "043C, 0250" and nothing more
    When 30 s pass
    Then the lamps should be told "043C, 0250, 0064" and nothing more

  @id:MASTER-021
  Scenario: A room changes at once, and without a pause the next row follows it
    Given room 4 "Stairs" is lit by
      | light  | usual | night | pause |
      | lamp 4 | 60    | 3     | 30000 |
      | lamp 5 | 90    | 3     | -     |
    And another master has set lamps 1, 4, 5 to level 200
    And master 1 "Floor" is
      | row    |
      | room 4 |
      | room 1 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should end on "0800, 0600, 0000"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should end on "0064, 063C, 085A"

  @id:MASTER-022
  Scenario: The light for the way comes on out of the dark too, and goes out in its time
    Given another master has set lamps 1, 3 to level 0
    And another master has set lamp 2 to level 200
    And master 1 "Floor" is
      | row    | off                  |
      | room 2 | off                  |
      | room 1 | night light for 20 s |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0200, 0003" and nothing more
    When 15 s pass
    Then the lamps should be told "0200, 0003" and nothing more
    When 5 s pass
    Then the lamps should be told "0200, 0003, 0000" and nothing more

  @id:MASTER-023
  Scenario: Every row comes on in its own way
    Given another master has set lamps 1, 2, 3, 4 to level 150
    And master 1 "Floor" is
      | row    | off        | on           |
      | room 1 | off        | as it was    |
      | room 2 | off        | by the table |
      | room 3 | left alone | left alone   |
      | lamp 4 | off        | at 120       |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000, 0200, 0600" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0678, 0250, 0096" and nothing more

  @id:MASTER-024
  Scenario: A key that only puts out lights nothing in a dark house and speaks to every row
    Given another master has set lamps 1, 2, 3 to level 0
    And master 1 "Floor" is
      | row    | off        |
      | room 1 | off        |
      | room 2 | off        |
      | room 3 | left alone |
    And key 1 leads master 1: off
    When key 1 is pressed
    Then the lamps should be told "0000, 0200" and nothing more

  @id:MASTER-025
  Scenario: A dark row is skipped together with its pause
    Given another master has set lamps 1, 3 to level 200
    And another master has set lamp 2 to level 0
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    | pause |
      | room 1 | -     |
      | room 2 | 60000 |
      | room 3 | -     |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0400" and nothing more

  @id:MASTER-026
  Scenario: A lamp whose light nobody knows is put out and not skipped, and it does not decide the way
    Given another master has set lamp 1 to level 200
    And master 1 "Floor" is
      | row    |
      | room 1 |
      | room 2 |
    And master 2 "Yard" is
      | row    |
      | room 2 |
    And key 1 leads master 1: toggle
    And key 2 leads master 2: toggle
    When key 1 is pressed
    Then the lamps should be told "0000, 0200" and nothing more
    When I restart the host stack
    Given the DALI mock transport trace is cleared
    When key 2 is pressed
    Then the lamps should be told "0250" and nothing more

  @id:MASTER-027
  Scenario: A row that is never lit does not hold the master from lighting the others
    Given another master has set lamp 1 to level 200
    And another master has set lamp 2 to level 0
    And master 1 "Floor" is
      | row    | on           |
      | room 1 | left alone   |
      | room 2 | by the table |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0250" and nothing more

  @id:MASTER-076
  Scenario: A lit row that is never put out does not hold the master from lighting the others
    Given another master has set lamp 1 to level 200
    And another master has set lamp 2 to level 0
    And master 1 "Floor" is
      | row    | off        |
      | room 1 | left alone |
      | room 2 | off        |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0250" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0250, 0200" and nothing more

  @id:MASTER-028
  Scenario: A room that its own key moves on the way is left to that key
    Given another master has set lamps 1, 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
      | room 3 |
    And key 1 leads master 1: toggle
    And key 2 leads room 2: usual_on
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When key 2 is pressed
    Then the lamps should be told "0000, 0250" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0250" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0250, 0400" and nothing more

  @id:MASTER-029
  Scenario: What the lamps were is forgotten when a night begins or ends, and the table takes its place
    Given it is 23:30 on a Wednesday
    And another master has set lamp 1 to level 150
    And master 1 "Floor" is
      | row    | on        |
      | room 1 | as it was |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When I begin the night in the house
    Then it should be night everywhere
    When I end the night in the house
    Then it should be night nowhere
    When key 1 is pressed
    Then the lamps should be told "0000, 0064" and nothing more

  @id:MASTER-030
  Scenario: After a restart nobody knows what the lamps were, and the table takes its place
    Given another master has set lamp 1 to level 150
    And master 1 "Floor" is
      | row    | on        |
      | room 1 | as it was |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When I restart the host stack
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "0064" and nothing more

  @id:MASTER-031
  Scenario: A nightlight is not put out by a master switch
    Given room 4 "Children" is lit by
      | light  | usual | night | nightlight |
      | lamp 4 | 60    | 3     | no         |
      | lamp 5 | 10    | 3     | yes        |
    And another master has set lamps 4, 5 to level 200
    And master 1 "Floor" is
      | row    |
      | room 4 |
    And key 1 leads master 1: off
    When key 1 is pressed
    Then the lamps should be told "0600" and nothing more

  @id:MASTER-032
  Scenario: A list saved on the way is for the next press, and this one ends as it began
    Given another master has set lamps 1, 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When I make master 1 of
      | row    |
      | room 3 |
    And 30 s pass
    Then the lamps should be told "0000, 0200" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0000, 0200, 0400" and nothing more

  @id:MASTER-033
  Scenario: The pause of a row stands between it and the next one both ways, and outlives a change of the common one
    Given another master has set lamps 1, 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":1500} is
      | row    | pause |
      | room 1 | 60000 |
      | room 2 | 0     |
      | room 3 | -     |
      | lamp 4 | -     |
    And another master has set lamp 4 to level 200
    And key 1 leads master 1: toggle
    When I change master 1 to {"pause_ms":30000}
    And key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200, 0400" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200, 0400, 0600" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "070A" and nothing more
    When 30 s pass
    Then the lamps should be told "070A, 043C, 0250" and nothing more
    When 60 s pass
    Then the lamps should be told "070A, 043C, 0250, 0064" and nothing more

  @id:MASTER-034
  Scenario: At night a master lights the night column, and a room that has none stays dark
    Given another master has set lamps 1, 2, 3 to level 0
    And master 1 "Floor" is
      | row    | on        |
      | room 1 | as it was |
      | room 2 | -         |
      | room 3 | -         |
    And key 1 leads master 1: toggle
    And it is 23:30 on a Wednesday
    When I begin the night in the house
    And key 1 is pressed
    Then the lamps should be told "0203, 0003" and nothing more

  @id:MASTER-036
  Scenario: The same key on the way turns back, the last one put out first, and every lamp is as it was
    Given another master has set lamp 1 to level 150
    And another master has set lamps 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
      | room 3 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0000, 0200, 02C8" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200, 02C8, 0096" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200, 02C8, 0096" and nothing more

  @id:MASTER-037
  Scenario: A second press of a key that only puts out goes on the same way
    Given another master has set lamps 1, 2 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
    And key 1 leads master 1: off
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200" and nothing more

  @id:MASTER-038
  Scenario: The screen turns a master switch by the same three words
    Given another master has set lamps 1, 2 to level 0
    And master 1 "Floor" is
      | row    |
      | room 1 |
      | room 2 |
    When I turn master 1: on
    Then the response status should be 204
    And the lamps should be told "0250, 0064" and nothing more
    Given the DALI mock transport trace is cleared
    When I turn master 1: toggle
    Then the response status should be 204
    And the lamps should be told "0000, 0200" and nothing more
    Given the DALI mock transport trace is cleared
    When I turn master 1: off
    Then the response status should be 204
    And the lamps should be told "0000, 0200" and nothing more

  @id:MASTER-039
  Scenario: Turning back while the light for the way burns gives the room the light it had
    Given another master has set lamp 1 to level 150
    And another master has set lamp 2 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    | off                  |
      | room 1 | night light for 20 s |
      | room 2 | off                  |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0003" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0003, 0096" and nothing more
    When 60 s pass
    Then the lamps should be told "0003, 0096" and nothing more

  @id:MASTER-040
  Scenario: The light for the way is not what the lamps were
    Given another master has set lamp 1 to level 150
    And master 1 "Floor" is
      | row    | off                  | on        |
      | room 1 | night light for 20 s | as it was |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0003" and nothing more
    When 20 s pass
    Then the lamps should be told "0003, 0000" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0003, 0000, 0096" and nothing more

  @id:MASTER-041
  Scenario Outline: The light for the way takes a nightlight out with it only when it lit it
    Given room 4 "Children" is lit by
      | light  | usual | night | nightlight |
      | lamp 4 | 60    | 3     | no         |
      | lamp 5 | 10    | 4     | yes        |
    And another master has set lamp 4 to level 200
    And another master has set lamp 5 to level <nightlight>
    And master 1 "Floor" is
      | row    | off                  |
      | room 4 | night light for 20 s |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should end on "0603, 0804"
    Given the DALI mock transport trace is cleared
    When 20 s pass
    Then the lamps should end on "<ends>"

    Examples:
      | nightlight | ends       |
      | 0          | 0600, 0800 |
      | 10         | 0600       |

  @id:MASTER-042
  Scenario: A lamp that stands in the list and that a room took later comes back as its first row found it
    Given another master has set lamp 4 to level 150
    And another master has set lamp 1 to level 200
    And master 1 "Floor" is
      | row    | on        |
      | lamp 4 | as it was |
      | room 1 | as it was |
    And key 1 leads master 1: toggle
    When room 1 is now lit by
      | light  | usual | night |
      | lamp 1 | 100   | 3     |
      | lamp 4 | 50    | 3     |
    And key 1 is pressed
    Then the lamps should end on "0000, 0600"
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should end on "00C8, 0696"

  @id:MASTER-043
  Scenario: A room that is deleted on the way is passed by
    Given another master has set lamps 1, 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    |
      | room 1 |
      | room 2 |
      | room 3 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When I delete room 2
    And 30 s pass
    And 30 s pass
    Then the lamps should be told "0000, 0400" and nothing more

  @id:MASTER-044
  Scenario: A lamp of a room that stands in the list by itself comes on by the table of its room
    Given another master has set lamps 1, 4 to level 0
    And master 1 "Floor" is
      | row    |
      | lamp 4 |
      | lamp 1 |
    And key 1 leads master 1: toggle
    And it is 23:30 on a Wednesday
    When key 1 is pressed
    Then the lamps should be told "0064, 070A" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0064, 070A, 0600, 0000" and nothing more
    When I begin the night in the house
    And key 1 is pressed
    Then the lamps should be told "0064, 070A, 0600, 0000, 0003, 070A" and nothing more

  @id:MASTER-045
  Scenario: The light for the way leaves a lamp without a night level burning to the end
    Given room 4 "Stairs" is lit by
      | light  | usual | night |
      | lamp 4 | 60    | 3     |
      | lamp 5 | 10    | -     |
    And another master has set lamps 4, 5 to level 200
    And master 1 "Floor" is
      | row    | off                  |
      | room 4 | night light for 20 s |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0603" and nothing more
    When 20 s pass
    Then the lamps should be told "0603, 0800, 0600" and nothing more

  @id:MASTER-046
  Scenario: A key that only lights raises a room at its light for the way, and nothing puts it out later
    Given another master has set lamp 1 to level 150
    And another master has set lamp 2 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    | off                  |
      | room 1 | night light for 20 s |
      | room 2 | off                  |
    And key 1 leads master 1: toggle
    And key 2 leads master 1: on
    When key 1 is pressed
    Then the lamps should be told "0003" and nothing more
    When key 2 is pressed
    Then the lamps should be told "0003, 0064" and nothing more
    When 60 s pass
    Then the lamps should be told "0003, 0064" and nothing more

  @id:MASTER-047
  Scenario: A third press forgets nothing of what the second had no time to bring back
    Given another master has set lamp 1 to level 150
    And another master has set lamps 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    | on        |
      | room 1 | as it was |
      | room 2 | as it was |
      | room 3 | as it was |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0000, 0200, 02C8" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0000, 0200, 02C8, 0200" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200, 02C8, 0200, 0400" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "04C8" and nothing more
    When 30 s pass
    Then the lamps should be told "04C8, 02C8" and nothing more
    When 30 s pass
    Then the lamps should be told "04C8, 02C8, 0096" and nothing more

  @id:MASTER-075
  Scenario: A fourth press lights what the second had no time to light
    Given another master has set lamp 1 to level 150
    And another master has set lamps 2, 3 to level 200
    And master 1 "Floor" with {"pause_ms":30000} is
      | row    | on        |
      | room 1 | as it was |
      | room 2 | as it was |
      | room 3 | as it was |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0000" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200" and nothing more
    When 30 s pass
    Then the lamps should be told "0000, 0200, 0400" and nothing more
    Given the DALI mock transport trace is cleared
    When key 1 is pressed
    Then the lamps should be told "04C8" and nothing more
    When 30 s pass
    Then the lamps should be told "04C8, 02C8" and nothing more
    When key 1 is pressed
    Then the lamps should be told "04C8, 02C8, 0200" and nothing more
    When key 1 is pressed
    Then the lamps should be told "04C8, 02C8, 0200, 02C8" and nothing more
    When 30 s pass
    Then the lamps should be told "04C8, 02C8, 0200, 02C8, 0096" and nothing more

  @id:MASTER-048
  Scenario: Of two nightlights only the one the light for the way lit goes out with it
    Given another master has set lamp 3 to level 200
    And another master has set lamp 4 to level 10
    And another master has set lamp 5 to level 0
    And master 1 "Floor" is
      | row    | off                  |
      | room 3 | night light for 20 s |
    And key 1 leads master 1: toggle
    When room 3 is now lit by
      | light  | usual | night | nightlight |
      | lamp 3 | 60    | 3     | no         |
      | lamp 4 | 10    | 5     | yes        |
      | lamp 5 | 10    | 4     | yes        |
    And key 1 is pressed
    Then the lamps should end on "0403, 0605, 0804"
    Given the DALI mock transport trace is cleared
    When 20 s pass
    Then the lamps should end on "0400, 0800"

  @id:MASTER-049
  Scenario: A lamp that stands in the list by itself takes the brightness of the group its room is lit by
    Given lamps 4 to 5 are in group 3
    And room 4 "Stairs" is lit by
      | light   | usual | night |
      | group 3 | 150   | 5     |
    And another master has set lamps 4, 5 to level 0
    And master 1 "Floor" is
      | row    |
      | lamp 4 |
    And key 1 leads master 1: toggle
    When key 1 is pressed
    Then the lamps should be told "0696" and nothing more
    When key 1 is pressed
    Then the lamps should be told "0696, 0600" and nothing more
    When I begin the night in the house
    And key 1 is pressed
    Then the lamps should be told "0696, 0600, 0605" and nothing more
