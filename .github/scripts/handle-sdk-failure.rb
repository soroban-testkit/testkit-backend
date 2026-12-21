#!/usr/bin/env ruby
# frozen_string_literal: true

# Handles scheduled SDK test failures by either creating a new issue or
# updating an existing one to deduplicate repeated failures of the same SDK line.
#
# Usage:
#   ruby .github/scripts/handle-sdk-failure.rb <owner> <repo> <run_id> <run_url>
#
# Environment variables:
#   GITHUB_TOKEN: GitHub API token for authentication

require 'net/http'
require 'json'
require 'uri'

def get_github_api(path)
  uri = URI("https://api.github.com#{path}")
  request = Net::HTTP::Get.new(uri)
  request['Authorization'] = "token #{ENV['GITHUB_TOKEN']}"
  request['Accept'] = 'application/vnd.github.v3+json'

  response = Net::HTTP.start(uri.hostname, uri.port, use_ssl: true) do |http|
    http.request(request)
  end

  JSON.parse(response.body) if response.is_a?(Net::HTTPSuccess)
end

def post_github_api(path, body)
  uri = URI("https://api.github.com#{path}")
  request = Net::HTTP::Post.new(uri)
  request['Authorization'] = "token #{ENV['GITHUB_TOKEN']}"
  request['Accept'] = 'application/vnd.github.v3+json'
  request['Content-Type'] = 'application/json'
  request.body = JSON.generate(body)

  response = Net::HTTP.start(uri.hostname, uri.port, use_ssl: true) do |http|
    http.request(request)
  end

  JSON.parse(response.body) if response.is_a?(Net::HTTPSuccess)
end

def patch_github_api(path, body)
  uri = URI("https://api.github.com#{path}")
  request = Net::HTTP::Patch.new(uri)
  request['Authorization'] = "token #{ENV['GITHUB_TOKEN']}"
  request['Accept'] = 'application/vnd.github.v3+json'
  request['Content-Type'] = 'application/json'
  request.body = JSON.generate(body)

  response = Net::HTTP.start(uri.hostname, uri.port, use_ssl: true) do |http|
    http.request(request)
  end

  JSON.parse(response.body) if response.is_a?(Net::HTTPSuccess)
end

owner, repo, run_id, run_url = ARGV

unless owner && repo && run_id && run_url
  warn 'Usage: ruby handle-sdk-failure.rb <owner> <repo> <run_id> <run_url>'
  exit 1
end

unless ENV['GITHUB_TOKEN']
  warn 'Error: GITHUB_TOKEN environment variable not set'
  exit 1
end

# Search for existing open issues for SDK failures
search_query = "repo:#{owner}/#{repo} type:issue state:open label:\"upstream-sdk\" label:ci"
search_path = "/search/issues?q=#{URI.encode_www_form_component(search_query)}"

existing_issues = get_github_api(search_path)
issues = existing_issues['items'] || []

# Try to find an existing open issue for the same SDK line
existing_issue = issues.find do |issue|
  issue['title'].include?('Scheduled latest-SDK test failed')
end

issue_body = "The weekly test against the latest stable soroban-sdk failed.\n\n**Run:** #{run_url}"

if existing_issue
  # Add run link as a comment to existing issue
  issue_number = existing_issue['number']
  comment_path = "/repos/#{owner}/#{repo}/issues/#{issue_number}/comments"
  post_github_api(comment_path, { body: "Failed again: #{run_url}" })

  # Reopen if closed
  if existing_issue['state'] == 'closed'
    patch_github_api("/repos/#{owner}/#{repo}/issues/#{issue_number}", { state: 'open' })
  end

  puts "Updated existing issue ##{issue_number}"
else
  # Create new issue
  create_path = "/repos/#{owner}/#{repo}/issues"
  new_issue = post_github_api(create_path,
                              {
                                title: "Scheduled latest-SDK test failed (run #{run_id})",
                                body: issue_body,
                                labels: ['ci', 'upstream-sdk']
                              })

  if new_issue
    puts "Created new issue ##{new_issue['number']}"
  else
    warn 'Failed to create issue'
    exit 1
  end
end
