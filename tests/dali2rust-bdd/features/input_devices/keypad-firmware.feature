@stage-R18
Feature: A new firmware reaches the buttons over the bus while they keep working

  The controller keeps one package, sends it to every chosen button at once and
  asks each of them for its version when it has restarted and again half an hour
  later. The buttons run their own firmware code on a simulated line.

  @id:KEYPAD-104
  Scenario: A cancel while one button tries the new firmware stops only the one still waited for
    Given a DALI bus with buttons at addresses "5, 6"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5, 6"
    Then the transfer waits at its page
    When the button at address 6 burns out
    And the held transfer goes on
    Then the buttons of the update stand as "5 trying, 6 not_answering"
    When I cancel the operation of the update
    Then the response status should be 202
    And the update of the buttons is eventually "trying"
    And the buttons of the update stand as "5 trying, 6 cancelled"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "cancelled"
    And the buttons of the update stand as "5 updated, 6 cancelled"
    And the operation of the update eventually is "cancelled"

  @id:KEYPAD-105
  Scenario: A controller that becomes the standby during the trial says the verdict is unknown
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 12 pages is uploaded for the buttons
    And I order the update of buttons "5"
    Then the update of the buttons is eventually "trying"
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "interrupted"
    And the buttons of the update stand as "5 verdict_unknown"
    And the operation of the update eventually is "failed"
    And button 5 on this bus runs firmware "2.0"

  @id:KEYPAD-106
  Scenario: A button that comes back gets the firmware after the others
    Given a DALI bus with buttons at addresses "5, 6"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5, 6"
    Then the transfer waits at its page
    When the button at address 6 burns out
    And the held transfer goes on
    Then the buttons of the update stand as "5 trying, 6 not_answering"
    When the button at address 6 has its wire back
    Then the update of the buttons is eventually "trying"
    And the buttons of the update stand as "5 trying, 6 trying"
    When half an hour passes on this bus
    Then the buttons of the update stand as "5 updated, 6 updated"
    And button 6 on this bus runs firmware "2.0"
    And the operation of the update eventually is "succeeded"

  @id:KEYPAD-107
  Scenario: While only a silent button is awaited the progress stands and nothing is estimated
    Given a DALI bus with buttons at addresses "5, 6"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5, 6"
    Then the transfer waits at its page
    When the button at address 6 burns out
    And the held transfer goes on
    Then the buttons of the update stand as "5 trying, 6 not_answering"
    And the update of the buttons is eventually "sending"
    And the update stands at 100 percent without an estimate

  @id:KEYPAD-108
  Scenario: A package survives a restart of the controller
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When firmware "2.0" of 12 pages is uploaded for the buttons
    And the controller under test restarts
    Then the JSON pointer "/package/version" at "/api/v1/button-firmware" should eventually be "2.0"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I order the update of buttons "5"
    Then the update of the buttons is eventually "trying"
    And button 5 on this bus runs firmware "2.0"

  @id:KEYPAD-109
  Scenario: An update whose package was lost over a restart ends as interrupted and says so
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5"
    Then the transfer waits at its page
    When the stored package decays and the controller under test restarts
    Then the update keeps its operation
    And the update of the buttons is eventually "interrupted"
    And the buttons of the update stand as "5 interrupted"
    And the operation of the update eventually is "failed"
    And the JSON pointer "/package" at "/api/v1/button-firmware" should eventually be null
    And button 5 on this bus runs firmware "1.0"

  @id:KEYPAD-110
  Scenario: One transfer updates two buttons and each is asked twice before it counts as updated
    Given a DALI bus with buttons at addresses "5, 6"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 12 pages is uploaded for the buttons
    Then the JSON pointer "/0/obstacle" at "/api/v1/button-firmware/buttons" should eventually be null
    When I order the update of buttons "5, 6"
    Then the response status should be 202
    And the update of the buttons is eventually "trying"
    And the buttons of the update stand as "5 trying, 6 trying"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 updated, 6 updated"
    And the operation of the update eventually is "succeeded"
    And button 5 on this bus runs firmware "2.0"
    And button 6 on this bus runs firmware "2.0"
    And the JSON pointer "/1/firmware_version" at "/api/v1/button-firmware/buttons" should eventually be "2.0"
    When I order the update of buttons "5"
    Then the response status should be 422
    And the JSON error should be "up_to_date"

  @id:KEYPAD-111
  Scenario: A button that cannot live with the new firmware goes back and is named
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 12 pages that never confirms itself is uploaded for the buttons
    And I order the update of buttons "5"
    Then the update of the buttons is eventually "trying"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 went_back"
    And the operation of the update eventually is "failed"
    And button 5 on this bus runs firmware "1.0"

  @id:KEYPAD-112
  Scenario: The parts of a package come in any order and twice, and a damaged one is never offered
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When the parts of firmware "2.0" of 250 pages are uploaded without part 1
    And the uploaded parts are declared a package
    Then the response status should be 409
    And the JSON pointer "/message" should be "parts_missing"
    When the parts of firmware "2.0" of 250 pages are uploaded backwards and twice with a damaged byte
    And the uploaded parts are declared a package
    Then the response status should be 422
    And the JSON error should be "package_block"
    And the JSON pointer "/package" at "/api/v1/button-firmware" should eventually be null
    When the parts of firmware "2.0" of 250 pages are uploaded backwards and twice
    And the uploaded parts are declared a package
    Then the response status should be 202
    And the JSON pointer "/package/version" at "/api/v1/button-firmware" should eventually be "2.0"
    When I send a DELETE request to "/api/v1/button-firmware/package"
    Then the response status should be 202
    And the JSON pointer "/package" at "/api/v1/button-firmware" should eventually be null
    When I order the update of buttons "5"
    Then the response status should be 409
    And the JSON pointer "/message" should be "no_package"

  @id:KEYPAD-143
  Scenario: An image meant for a programmer is not taken as firmware for the buttons
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When the parts of a service image "2.0" of 12 pages are uploaded
    And the uploaded parts are declared a package
    Then the response status should be 422
    And the JSON error should be "image_for_service"
    And the JSON pointer "/package" at "/api/v1/button-firmware" should eventually be null

  @id:KEYPAD-113
  Scenario: While a transfer runs the package stays and nothing else takes the segment
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5"
    Then the transfer waits at its page
    When the parts of firmware "2.1" of 12 pages are uploaded without part 1
    Then the response status should be 409
    And the JSON pointer "/message" should be "update_in_progress"
    When the uploaded parts are declared a package
    Then the response status should be 409
    And the JSON pointer "/message" should be "update_in_progress"
    When I send a DELETE request to "/api/v1/button-firmware/package"
    Then the response status should be 409
    And the JSON pointer "/package/version" at "/api/v1/button-firmware" should eventually be "2.0"
    When I order the update of buttons "5"
    Then the response status should be 409
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/scan"
    Then the response status should be 409
    And the JSON pointer "/message" should be "button_update_active"
    When I POST JSON {"mode":"refresh_known"} to "/api/v1/adapters/0/discovery-runs"
    Then the response status should be 409
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the response status should be 409
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/identify"
    Then the response status should be 409
    When I POST JSON {"new_short_address":6} to "/api/v1/adapters/0/input-devices/5/button/replace"
    Then the response status should be 409
    And the JSON pointer "/message" should be "button_update_active"
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/factory-reset"
    Then the response status should be 409
    And the JSON pointer "/message" should be "button_update_active"
    When the held transfer goes on
    Then the update of the buttons is eventually "trying"

  @id:KEYPAD-114
  Scenario: A cancelled update leaves the buttons on the firmware they run
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5"
    Then the transfer waits at its page
    When I cancel the operation of the update
    Then the response status should be 202
    When the held transfer goes on
    Then the operation of the update eventually is "cancelled"
    And the buttons of the update stand as "5 cancelled"
    When I cancel the operation of the update
    Then the response status should be 409
    And the JSON pointer "/message" should be "already_finished"
    And button 5 on this bus runs firmware "1.0"
    When input devices are scanned on adapter 0 and the scan succeeds
    And I POST JSON {} to the cancellation of the last operation
    Then the response status should be 409
    And the JSON pointer "/message" should be "not_cancellable"
    When I send a POST request to "/api/v1/operations/no-such-operation/cancel"
    Then the response status should be 404

  @id:KEYPAD-115
  Scenario: An update whose buttons already try the new firmware is no longer cancelled
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 12 pages is uploaded for the buttons
    And I order the update of buttons "5"
    Then the update of the buttons is eventually "trying"
    When I cancel the operation of the update
    Then the response status should be 409
    And the JSON pointer "/message" should be "too_late_to_cancel"

  @id:KEYPAD-116
  Scenario: A controller that restarts goes on with the update from its checkpoint
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5"
    Then the transfer waits at its page
    When the controller under test restarts
    Then the update keeps its operation
    And the update of the buttons is eventually "trying"
    And pages 1 to 30 went over the bus once
    When half an hour passes on this bus
    Then the buttons of the update stand as "5 updated"
    And the operation of the update eventually is "succeeded"
    And button 5 on this bus runs firmware "2.0"

  @id:KEYPAD-117
  Scenario: A transfer goes on when the bus has its power back
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5"
    Then the transfer waits at its page
    And button 5 was opened for the transfer once
    When this bus loses its power for 3 seconds
    And the held transfer goes on
    Then the update of the buttons is eventually "trying"
    And button 5 was opened for the transfer twice
    And button 5 on this bus runs firmware "2.0"

  @id:KEYPAD-118
  Scenario: A button that dies during the transfer does not keep the others
    Given a DALI bus with buttons at addresses "5, 6"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5, 6"
    Then the transfer waits at its page
    When the button at address 6 burns out
    And the held transfer goes on
    Then the buttons of the update stand as "5 trying, 6 not_answering"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "trying"
    And the buttons of the update stand as "5 trying, 6 no_answer"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 updated, 6 no_answer"
    And the operation of the update eventually is "failed"

  @id:KEYPAD-119
  Scenario: Keys, lamps and rules work during the transfer
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And button 5 asks the controllers of device group 31
    And key 1 of button 5 toggles group 3
    And key 1 of button 5 uses event scheme 2
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I PUT JSON {"base_revision":0,"source":"rule \"on\" {\n  when input(dev=5, inst=0) is short_press\n  do broadcast.on()\n}\n"} to "/api/v1/rules"
    Then the last operation eventually succeeds
    When firmware "2.0" of 250 pages is uploaded for the buttons
    And I order the update of buttons "5"
    And a person holds key 1 of button 5 for 200 ms during the transfer
    Then lamps 20 and 21 on this bus turn on
    And the update of the buttons is eventually "trying"
    And the lamps turned on before the last page of the transfer

  @id:KEYPAD-120
  Scenario: A controller that became the standby leaves the update interrupted
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 250 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5"
    Then the transfer waits at its page
    When I PATCH JSON {"enabled":true,"role":"standby","boot_listen_ms":0} to "/api/v1/settings/redundancy"
    And the held transfer goes on
    Then the JSON pointer "/active" at "/api/v1/redundancy" should eventually be "false"
    And the update of the buttons is eventually "interrupted"
    And the buttons of the update stand as "5 interrupted"
    And the operation of the update eventually is "failed"

  @id:KEYPAD-121
  Scenario: The WebSocket mirrors the update to whoever watches the operations
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 12 pages is uploaded for the buttons
    Given an open WebSocket connection
    And the WebSocket client is subscribed to "operations"
    When I order the update of buttons "5"
    Then the WebSocket client sees the update "sending" and then "trying"
    And the last such frame is the answer of "/api/v1/button-firmware" word for word

  @id:KEYPAD-122
  Scenario: A button that acts itself is updated without ever sending an event and stays as it was
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And key 1 of button 5 toggles group 3
    And key 1 of button 5 uses event scheme 2
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When firmware "2.0" of 250 pages is uploaded for the buttons
    And I order the update of buttons "5"
    And a person holds key 1 of button 5 for 200 ms during the transfer
    Then lamps 20 and 21 on this bus turn on
    And the update of the buttons is eventually "trying"
    And the buttons of the update stand as "5 trying"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 updated"
    And the operation of the update eventually is "succeeded"
    And button 5 on this bus runs firmware "2.0"
    And no button on this bus ever sent an input event
    And the JSON pointer "/presence/link" at "/api/v1/adapters/0/input-devices/5/button" should eventually be "present"
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/5/button/settings" should eventually be "autonomous"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "87 93, 87 00"
    And lamps 20 and 21 on this bus turn off

  @id:KEYPAD-123
  Scenario: A key saved while its button takes a new firmware works at once and outlives the update
    Given a DALI bus with buttons at addresses "5"
    And lamps 20 and 21 in group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5"
    Then the transfer waits at its page
    When I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    When the held transfer goes on
    Then the last operation eventually succeeds within the full-segment budget
    And the update of the buttons is eventually "trying"
    And the settings of the button were written before the last page of the transfer
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 updated"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on
    And the controller under test sent the lamp command "86 C8" exactly once

  @id:KEYPAD-124
  Scenario: An update asked for behind a key save and a factory reset comes after both
    Given a DALI bus with buttons at addresses "5, 6"
    And lamps 20 and 21 in group 3
    And key 1 of button 6 toggles group 3
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/5/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/5/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/6/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/mode" at "/api/v1/adapters/0/input-devices/6/button/settings" should eventually be "autonomous"
    When firmware "2.0" of 12 pages is uploaded for the buttons
    And I PUT JSON {"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":200}} to "/api/v1/adapters/0/input-devices/5/keys/0/short_press"
    Then the response status should be 202
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/6/button/factory-reset"
    Then the response status should be 202
    When I order the update of buttons "5, 6"
    Then the response status should be 202
    And the update of the buttons is eventually "trying"
    And the JSON pointer "/action/kind" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "toggle"
    And the JSON pointer "/events_ready" at "/api/v1/adapters/0/input-devices/5/keys/0/short_press" should eventually be "true"
    And the JSON pointer "/without_controller/action" at "/api/v1/adapters/0/input-devices/6/keys/0/short_press" should eventually be null
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 updated, 6 updated"
    When a person holds key 1 of button 6 for 200 ms
    Then the bus heard from the buttons exactly "82 80 02"
    When a person holds key 1 of button 5 for 200 ms
    Then the bus heard from the buttons exactly "0A 80 02, BF FE 3D"
    And lamps 20 and 21 on this bus turn on

  @id:KEYPAD-125
  Scenario: An update by a list read before a replacement does not reach the new button at that address
    Given a DALI bus with buttons at addresses "0"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/presence/controllers_group" at "/api/v1/adapters/0/input-devices/0/button" should eventually be 31
    When I POST JSON {} to "/api/v1/adapters/0/input-devices/0/button/settings/refresh"
    Then the last operation eventually succeeds within the full-segment budget
    When the button at address 0 burns out
    And a new button without an address is wired to this bus
    And I POST JSON {} to "/api/v1/adapters/0/input-devices/commission"
    Then the last operation eventually succeeds within the full-segment budget
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/1/button" should eventually be "DB4BB76875C50EF7"
    When firmware "2.0" of 12 pages is uploaded for the buttons
    And the package and the buttons are read
    And I POST JSON {"new_short_address":1} to "/api/v1/adapters/0/input-devices/0/button/replace"
    Then the last operation eventually succeeds within the full-segment budget
    And the JSON pointer "/identity/serial" at "/api/v1/adapters/0/input-devices/0/button" should eventually be "DB4BB76875C50EF7"
    When I order the update of buttons "0" by that reading
    Then the response status should be 409
    And the JSON pointer "/message" should be "button_replaced"
    When I order the update of buttons "0"
    Then the response status should be 202
    And the update of the buttons is eventually "trying"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "0 updated"
    And the operation of the update eventually is "succeeded"

  @id:KEYPAD-144
  Scenario: An update reaches only the button and carries only the package the person saw
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 12 pages is uploaded for the buttons
    And the package and the buttons are read
    And firmware "2.0" of 13 pages is uploaded for the buttons
    And I order the update of buttons "5" by that reading
    Then the response status should be 409
    And the JSON pointer "/message" should be "package_changed"
    When the button at address 5 is swapped for another one at the same address
    And I order the update of buttons "5"
    Then the response status should be 202
    And the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 replaced"
    And the operation of the update eventually is "failed"
    And button 5 was never opened for the transfer
    And button 5 on this bus runs firmware "1.0"
    When input devices are scanned on adapter 0 and the scan succeeds
    Then the JSON pointer "/0/in_update" at "/api/v1/button-firmware/buttons" should eventually be "false"
    When I order the update of buttons "5"
    Then the update of the buttons is eventually "trying"
    And button 5 on this bus runs firmware "2.0"

  @id:KEYPAD-145
  Scenario: A button swapped for another during the transfer leaves the new one as it was
    Given a DALI bus with buttons at addresses "5, 6"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 60 pages is uploaded for the buttons
    And the transfer is held at page 40
    And I order the update of buttons "5, 6"
    Then the transfer waits at its page
    When the button at address 6 is swapped for another one at the same address
    And the held transfer goes on
    Then the update of the buttons is eventually "trying"
    And the buttons of the update stand as "5 trying, 6 replaced"
    When half an hour passes on this bus
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 updated, 6 replaced"
    And the operation of the update eventually is "failed"
    And button 6 on this bus runs firmware "1.0"

  @id:KEYPAD-146
  Scenario: A button that cannot store its choice of the new image is not said to have gone back
    Given a DALI bus with buttons at addresses "5"
    And the controller under test runs on this bus
    When input devices are scanned on adapter 0 and the scan succeeds
    And firmware "2.0" of 12 pages is uploaded for the buttons
    And the memory of button 5 stores no choice of an image
    And I order the update of buttons "5"
    Then the update of the buttons is eventually "completed"
    And the buttons of the update stand as "5 not_started"
    And the operation of the update eventually is "failed"
    And button 5 on this bus runs firmware "1.0"
