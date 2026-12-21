@stage-X1
Feature: Changes from another site's page
  As an operator whose browser also visits other sites
  I want a change that a foreign page sends to be refused before its route
  So that opening a page elsewhere cannot command the lighting through my browser

  @id:SYS-256
  Scenario: A change sent from another site's page is refused and changes nothing
    When I send a PATCH request with JSON {"name":"Hijacked"} to "/api/v1/adapters/0" from origin "http://evil.example"
    Then the response status should be 403
    And the JSON error should be "cross_origin_refused"
    And the response header "X-Dali2rust-Role" should be "active"
    When I send a GET request to "/api/v1/adapters/0"
    Then the response status should be 200
    And the JSON field "name" should be "Main DALI"

  @id:SYS-257
  Scenario: The controller's own page changes it, and another site's page may still read
    When I send a PATCH request with JSON {"name":"Own Page"} to "/api/v1/adapters/0" from origin "http://127.0.0.1"
    Then the response status should be 200
    And the JSON field "name" should be "Own Page"
    When I send a GET request with JSON {} to "/api/v1/adapters/0" from origin "http://evil.example"
    Then the response status should be 200
    And the JSON field "name" should be "Own Page"

  @id:SYS-267
  Scenario: A read without an Origin still needs a controller address
    When I send GET to "/api/v1/firmware" with Host "unrelated.invalid"
    Then the response status should be 403
    And the JSON error should be "cross_origin_refused"

  @id:SYS-268
  Scenario: A matching Origin cannot authorize an unrelated Host
    When I send PATCH to "/api/v1/adapters/0" with Host and Origin for "unrelated.invalid"
    Then the response status should be 403
    And the JSON error should be "cross_origin_refused"
    When I send a GET request to "/api/v1/adapters/0"
    Then the JSON field "name" should be "Main DALI"
