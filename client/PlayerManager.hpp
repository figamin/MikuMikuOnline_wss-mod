//
// PlayerManager.hpp
//

#pragma once

#include <map>
#include <vector>
#include <array>
#include "Player.hpp"
#include "ManagerAccessor.hpp"
#include "ResourceManager.hpp"
#include "ui/UIList.hpp"
#include "ui/UILabel.hpp"

class CharacterManager;
class CharacterDataProvider;
class Timer;
typedef std::shared_ptr<Timer> TimerPtr;

class Stage;
typedef std::shared_ptr<Stage> StagePtr;

class InputManager;

class PlayerManager : public std::enable_shared_from_this<PlayerManager> {
    public:
        PlayerManager(const ManagerAccessorPtr& manager_accessor = ManagerAccessorPtr());
        ~PlayerManager();

        void Init();
        void ProcessInput(InputManager* input);
        void Update();
        void Draw();

		void ResetStage();

        uint32_t GetCurrentUserRevision(uint32_t user_id);
        void ApplyRevisionPatch(const std::string& patch);

        PlayerPtr GetFromId(unsigned int user_id);
        PlayerPtr GetMyself();
        std::vector<PlayerPtr> GetAll();

        // Update the player's position
        void UpdatePlayerPosition(unsigned int user_id, const PlayerPosition& pos);

        std::shared_ptr<CharacterManager> charmgr() const;
        std::map<unsigned int, std::unique_ptr<CharacterDataProvider>>& char_data_providers();

        TimerPtr timer() const;

    private:
        TimerPtr timer_;

        ManagerAccessorPtr manager_accessor_;
        std::map<unsigned int, PlayerPtr> login_players_;

        std::shared_ptr<CharacterManager> charmgr_;
        std::map<unsigned int, std::unique_ptr<CharacterDataProvider>> char_data_providers_;

		const std::shared_ptr<StagePtr> stage_ptr_holder_;

        int font_handle_;
        std::array<int, 4> name_tip_image_handle_;

        template <typename CharacterType>
        void AddCharacter(unsigned int character_id, const tstring& model_name);
        template <typename CharacterType>
        void AddCharacter(unsigned int character_id, const ModelHandle& model);
        void RemoveCharacter(unsigned int user_id);

        std::map<unsigned int, std::pair<std::string, ModelHandle>> pending_models_;

		UIList user_action_list_;
		bool show_action_list_;
};

typedef std::shared_ptr<PlayerManager> PlayerManagerPtr;
typedef std::weak_ptr<PlayerManager> PlayerManagerWeakPtr;
