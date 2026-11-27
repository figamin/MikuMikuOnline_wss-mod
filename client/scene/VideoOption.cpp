
#include "VideoOption.hpp"
#include "../ConfigManager.hpp"
#include "../InputManager.hpp"
#include "../Language.hpp"
#include "../VideoMode.hpp"
#include <algorithm>

namespace scene {

namespace {

	tstring ResolutionText(const VideoMode::Resolution& r)
	{
		return (tformat(_T("%d x %d")) % r.first % r.second).str();
	}

}

VideoTab::VideoTab(const ManagerAccessorPtr& manager_accessor) :
	OptionTabBase(_LT("option.video.name"), manager_accessor)
{
	auto resolutions = std::make_shared<std::vector<VideoMode::Resolution>>(
		VideoMode::AvailableResolutions());

	std::vector<tstring> resolution_names;
	BOOST_FOREACH(const auto& r, *resolutions) {
		resolution_names.push_back(ResolutionText(r));
	}

	items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.video.window_mode"),
		_LT("option.video.window_mode_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int {
			auto config_manager = manager_accessor->config_manager().lock();
			return config_manager->window_mode();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value) {
			if (auto config_manager = manager_accessor->config_manager().lock()) {
				if (config_manager->window_mode() != value) {
					config_manager->set_window_mode(value);
					VideoMode::RequestApply(config_manager);
				}
			}
		}),
		manager_accessor));

	items_.push_back(std::make_shared<SelectorItem>(
		_LT("option.video.resolution"),
		resolution_names,
		_LT("option.video.resolution_desktop"),
		[manager_accessor, resolutions]() -> int {
			auto config_manager = manager_accessor->config_manager().lock();
			if (!config_manager || config_manager->window_mode() == VideoMode::BORDERLESS) {
				return -1;
			}
			VideoMode::Resolution current(config_manager->resolution_width(),
				config_manager->resolution_height());
			auto it = std::find(resolutions->begin(), resolutions->end(), current);
			if (it != resolutions->end()) {
				return it - resolutions->begin();
			}
			int index = 0;
			for (size_t i = 0; i < resolutions->size(); ++i) {
				if ((*resolutions)[i].first <= current.first && (*resolutions)[i].second <= current.second) {
					index = i;
				}
			}
			return index;
		},
		[manager_accessor, resolutions](int index) {
			if (index < 0 || index >= static_cast<int>(resolutions->size())) {
				return;
			}
			if (auto config_manager = manager_accessor->config_manager().lock()) {
				const auto& r = (*resolutions)[index];
				config_manager->set_resolution(r.first, r.second);
				VideoMode::RequestApply(config_manager);
			}
		},
		manager_accessor));

	items_.push_back(std::make_shared<RadioButtonItem>(
		_LT("option.video.antialias"),
		_LT("option.video.antialias_json"),
		std::make_shared<RadioButtonItemGetter>(
		[manager_accessor]() -> int {
			auto config_manager = manager_accessor->config_manager().lock();
			return config_manager->antialias_samples();
		}),
		std::make_shared<RadioButtonItemSetter>(
		[manager_accessor](int value) {
			if (auto config_manager = manager_accessor->config_manager().lock()) {
				config_manager->set_antialias_samples(value);
				config_manager->SaveOptions();
			}
		}),
		manager_accessor));

	items_.push_back(std::make_shared<DescriptionItem>(
		_LT("option.video.antialias_note"), manager_accessor));
}


SelectorItem::SelectorItem(const tstring& name,
	const std::vector<tstring>& values,
	const tstring& disabled_text,
	const IndexGetter& getter,
	const IndexSetter& setter,
	const ManagerAccessorPtr& manager_accessor) :
		OptionItemBase(manager_accessor),
		name_(name),
		values_(values),
		disabled_text_(disabled_text),
		getter_(getter),
		setter_(setter),
		value_width_(0),
		hover_prev_(false),
		hover_next_(false)
{
	bg_image_handle_ = ResourceManager::LoadCachedDivGraph<4>(
		_T("system/images/gui/gui_option_selecting_bg.png"), 4, 1, 12, 24);

	std::vector<tstring> all(values_);
	all.push_back(disabled_text_);
	BOOST_FOREACH(const auto& text, all) {
		value_width_ = std::max(value_width_, GetDrawStringWidthToHandle(
			text.c_str(), text.size(), ResourceManager::default_font_handle()));
	}
}

void SelectorItem::Update()
{
}

void SelectorItem::ProcessInput(InputManager* input)
{
	const int index = getter_();
	const int arrow_width = 12;
	const int prev_left = base_rect_.x + 192;
	const int value_left = prev_left + arrow_width + 20;
	const int next_left = value_left + value_width_ + 20;

	auto inside = [&](int left, int width) {
		return left <= input->GetMouseX() && input->GetMouseX() <= left + width
			&& base_rect_.y <= input->GetMouseY() && input->GetMouseY() <= base_rect_.y + height();
	};

	hover_prev_ = index >= 0 && inside(prev_left, arrow_width);
	hover_next_ = index >= 0 && inside(next_left, arrow_width);

	if (input->GetMouseLeftCount() == 1) {
		if (hover_prev_ && index > 0) {
			setter_(index - 1);
		} else if (hover_next_ && index + 1 < static_cast<int>(values_.size())) {
			setter_(index + 1);
		}
	}
}

void SelectorItem::DrawButton(int left, int width, const tstring& text, bool active, bool hover)
{
	const int right = left + width;
	if (!active) {
		SetDrawBlendMode(hover ? DX_BLENDMODE_ALPHA : DX_BLENDMODE_SUB, hover ? 100 : 40);
	}
	DrawGraph(left - 8, base_rect_.y - 4, *bg_image_handle_[0], TRUE);
	DrawRectExtendGraphF(left - 8 + 12, base_rect_.y - 4,
		right - 12 + 8, base_rect_.y + 20,
		0, 0, 1, 24, *bg_image_handle_[2], TRUE);
	DrawGraph(right - 16 + 12, base_rect_.y - 4, *bg_image_handle_[3], TRUE);
	SetDrawBlendMode(DX_BLENDMODE_NOBLEND, 0);

	int text_width = GetDrawStringWidthToHandle(text.c_str(), text.size(),
		ResourceManager::default_font_handle());
	DrawStringToHandle(left + (width - text_width) / 2, base_rect_.y,
		text.c_str(), GetColor(0, 0, 0), ResourceManager::default_font_handle());
}

void SelectorItem::Draw()
{
	DrawStringToHandle(base_rect_.x, base_rect_.y,
		name_.c_str(), GetColor(58, 133, 86), ResourceManager::default_font_handle());

	const int index = getter_();
	const bool enabled = index >= 0 && index < static_cast<int>(values_.size());
	const int arrow_width = 12;
	const int prev_left = base_rect_.x + 192;
	const int value_left = prev_left + arrow_width + 20;
	const int next_left = value_left + value_width_ + 20;

	if (enabled) {
		DrawButton(prev_left, arrow_width, _T("<"), false, hover_prev_ && index > 0);
	}
	DrawButton(value_left, value_width_, enabled ? values_[index] : disabled_text_, enabled, false);
	if (enabled) {
		DrawButton(next_left, arrow_width, _T(">"), false,
			hover_next_ && index + 1 < static_cast<int>(values_.size()));
	}
}

int SelectorItem::height() const
{
	return 24;
}

}
