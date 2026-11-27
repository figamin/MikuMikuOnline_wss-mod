
#pragma once

#include <memory>
#include <string>
#include <utility>
#include <vector>

class ConfigManager;
typedef std::shared_ptr<ConfigManager> ConfigManagerPtr;

namespace VideoMode {

	enum WindowMode {
		WINDOWED = 0,
		FULLSCREEN = 1,
		BORDERLESS = 2
	};

	typedef std::pair<int, int> Resolution;

	Resolution DesktopSize();

	std::vector<Resolution> AvailableResolutions();

	void SetupBeforeInit(const ConfigManager& config);

	void RequestApply(const ConfigManagerPtr& config);

	void ApplyPending();

}
